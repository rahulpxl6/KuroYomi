package yomi.host

import android.app.Application
import android.content.Context
import eu.kanade.tachiyomi.network.BrowserFetch
import eu.kanade.tachiyomi.network.CloudflareChallengeException
import eu.kanade.tachiyomi.network.GET
import eu.kanade.tachiyomi.network.NetworkHelper
import eu.kanade.tachiyomi.network.awaitSuccess
import okio.buffer
import okio.sink
import okhttp3.HttpUrl.Companion.toHttpUrl
import uy.kohesive.injekt.api.get
import eu.kanade.tachiyomi.source.CatalogueSource
import eu.kanade.tachiyomi.source.Source
import eu.kanade.tachiyomi.source.SourceFactory
import eu.kanade.tachiyomi.source.model.MangasPage
import eu.kanade.tachiyomi.source.model.Page
import eu.kanade.tachiyomi.source.model.SChapter
import eu.kanade.tachiyomi.source.model.SManga
import eu.kanade.tachiyomi.source.model.UpdateStrategy
import eu.kanade.tachiyomi.source.online.HttpSource
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.floatOrNull
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.longOrNull
import kotlinx.serialization.json.put
import uy.kohesive.injekt.Injekt
import uy.kohesive.injekt.api.addSingleton
import uy.kohesive.injekt.api.addSingletonFactory
import java.io.File
import java.io.FileDescriptor
import java.io.FileOutputStream
import java.io.IOException
import java.io.PrintStream
import java.net.URLClassLoader
import java.security.CodeSigner
import java.security.MessageDigest
import java.security.cert.Certificate
import java.util.Locale
import java.util.concurrent.ConcurrentHashMap
import java.util.jar.JarFile

/** Extension host. One JSON request per line on stdin, one reply per line on stdout, in any order. */
fun main(args: Array<String>) {
    Protocol.out = PrintStream(FileOutputStream(FileDescriptor.out), true, Charsets.UTF_8)
    System.setOut(System.err) // anything an extension prints must not corrupt the protocol

    Context.setDataDir(File(args.getOrNull(0) ?: System.getenv("NANO_HOST_DATA") ?: "${System.getProperty("user.home")}/.yomi-host"))
    val app = Application()
    downloadsDir().deleteRecursively() // leftovers from a run that crashed before the app read them
    val json = Json { ignoreUnknownKeys = true; explicitNulls = false }
    Injekt.addSingleton<Application>(app)
    Injekt.addSingleton(NetworkHelper(app))
    Injekt.addSingleton(json)
    // Mihon provides these too, and extensions fetch them by type (MANGA Plus needs ProtoBuf).
    Injekt.addSingleton<kotlinx.serialization.protobuf.ProtoBuf>(kotlinx.serialization.protobuf.ProtoBuf)

    val host = Host()
    val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    runBlocking {
        // readLine() uses the system charset, which isn't UTF-8 on Windows before Java 18.
        val input = System.`in`.bufferedReader(Charsets.UTF_8)
        var requestedShutdown = false
        for (line in generateSequence(input::readLine)) {
            if (line.isBlank()) continue
            val req = try {
                Json.parseToJsonElement(line).jsonObject
            } catch (e: Exception) {
                Protocol.send(buildJsonObject { put("id", JsonNull); put("error", "bad request: ${e.message}") }.toString())
                continue
            }
            // Events from the app's web views aren't requests.
            if (isWvEvent(req)) {
                runCatching { WebViews.onEvent(req) }.onFailure { it.printStackTrace() }
                continue
            }
            val opName = (req["op"] as? JsonPrimitive)?.takeIf { it !is JsonNull }?.content
            if (opName == "shutdown") {
                runCatching { Injekt.get<NetworkHelper>().cookieJar.flush() }
                Protocol.send(buildJsonObject { put("id", req["id"] ?: JsonNull); put("result", JsonPrimitive(true)) }.toString())
                requestedShutdown = true
                break
            }
            scope.launch {
                val id = req["id"] ?: JsonNull
                val reply = try {
                    buildJsonObject { put("id", id); put("result", host.handle(req)) }
                } catch (e: CancellationException) {
                    throw e
                } catch (e: Throwable) {
                    buildJsonObject {
                        put("id", id)
                        // Wrappers like ExceptionInInitializerError hide the real reason, so report the whole chain.
                        put("error", generateSequence(e) { it.cause }.joinToString(" <- ") { "${it::class.java.name}: ${it.message}" })
                        e.printStackTrace()
                        System.err.println(android.util.Log.RULE)
                        // Extensions may wrap it, so look through the cause chain.
                        generateSequence(e) { it.cause }.filterIsInstance<CloudflareChallengeException>().firstOrNull()?.let {
                            put("challenge", buildJsonObject { put("url", it.url); put("userAgent", it.userAgent) })
                        }
                    }
                }
                Protocol.send(reply.toString())
            }
        }
        // stdin closed or shutdown requested. Let in-flight requests finish briefly, then exit (OkHttp threads keep JVM alive).
        val waitMs = if (requestedShutdown) 3_000L else 10_000L
        kotlinx.coroutines.withTimeoutOrNull(waitMs) {
            scope.coroutineContext[kotlinx.coroutines.Job]!!.children.forEach { it.join() }
        }
    }
    kotlin.system.exitProcess(0)
}

private val PKG_RE = Regex("""package="([^"]+)"""")
private val VERSION_RE = Regex("""android:versionName="([^"]+)"""")
private val LABEL_RE = Regex("""android:label="([^"]+)"""")
private val ENTRY_RE = Regex("""android:name="tachiyomi\.extension\.class"\s+android:value="([^"]+)"""")
private val EXT_LIB_MANIFEST_RE = Regex("""android:name="(?:tachiyomi|mihon)\.extension\.lib\.version"\s+android:value="([^"]+)"""")

class Host {
    private val sources = ConcurrentHashMap<String, Source>()
    private val instantiateLock = Any()

    suspend fun handle(req: JsonObject): JsonElement {
        fun str(k: String) = req.s(k) ?: throw IllegalArgumentException("missing '$k'")
        fun source() = sources[str("source")] ?: throw IllegalArgumentException("unknown source ${str("source")}")
        fun page() = req.intOrNull("page") ?: 1

        return when (str("op")) {
            "inspect" -> inspect(File(str("jar")))
            "load" -> JsonArray(load(File(str("jar")), str("signingKey")).map { it.toJson() })
            "popular" -> source().getPopularManga(page()).toJson()
            "latest" -> source().getLatestUpdates(page()).toJson()
            "filters" -> source().getFilterList().toJson()
            // Filters come back in the shape "filters" returned and are applied to a fresh list.
            "search" -> source().let { src ->
                val filters = src.getFilterList()
                (req["filters"] as? JsonArray)?.let { filters.applyJson(it) }
                val query = req.s("query") ?: ""
                val found = src.getSearchManga(page(), query, filters)
                // Sites keep titles with a straight or a curly apostrophe, so try the other when nothing matches.
                otherApostrophe(query)?.takeIf { page() == 1 && found.mangas.isEmpty() }?.let { src.getSearchManga(1, it, filters) } ?: found
            }.toJson()
            "update" -> {
                val input = mangaFrom((req["manga"] as? JsonObject) ?: throw IllegalArgumentException("missing 'manga'"))
                val u = source().getMangaUpdate(
                    input,
                    (req["chapters"] as? JsonArray)?.map { chapterFrom(it.jsonObject) } ?: emptyList(),
                    req.boolOrNull("needsDetails") ?: true,
                    req.boolOrNull("needsChapters") ?: true,
                )
                buildJsonObject {
                    // Like Mihon, never take the URL from details. Some return an empty one.
                    u.manga.url = input.url
                    if (runCatching { u.manga.title }.isFailure) u.manga.title = input.title
                    put("manga", u.manga.toJson())
                    put("chapters", JsonArray(u.chapters.map { it.toJson() }))
                }
            }
            // The series' page on the site. Extensions that keep only an id in the url build the link here.
            "mangaUrl" -> {
                val src = source() as? HttpSource ?: throw IllegalArgumentException("not an HttpSource")
                val manga = mangaFrom((req["manga"] as? JsonObject) ?: throw IllegalArgumentException("missing 'manga'"))
                // Throwable, since one built against an API where this had a default throws AbstractMethodError.
                val url = runCatching { src.getMangaUrl(manga) }
                    .onFailure { if (it is CancellationException) throw it }
                    .getOrNull()
                    ?.takeIf { it.isNotBlank() }
                    ?: resolveHttpUrl(src.baseUrl, manga.url)
                JsonPrimitive(url)
            }
            // The chapter's page on the site, for its comments. Built the same way as "mangaUrl".
            "chapterUrl" -> {
                val src = source() as? HttpSource ?: throw IllegalArgumentException("not an HttpSource")
                val chapter = chapterFrom((req["chapter"] as? JsonObject) ?: throw IllegalArgumentException("missing 'chapter'"))
                val url = runCatching { src.getChapterUrl(chapter) }
                    .onFailure { if (it is CancellationException) throw it }
                    .getOrNull()
                    ?.takeIf { it.isNotBlank() }
                    ?: resolveHttpUrl(src.baseUrl, chapter.url)
                JsonPrimitive(url)
            }
            "pages" -> JsonArray(source().getPageList(chapterFrom((req["chapter"] as? JsonObject) ?: throw IllegalArgumentException("missing 'chapter'"))).map { it.toJson() })
            // Downloads through the source's client so its interceptors (decryption, auth) run, then replies with the file path.
            "download" -> {
                val src = source() as? HttpSource ?: throw IllegalArgumentException("not an HttpSource")
                val request = (req["page"] as? JsonObject)?.let { p ->
                    val index = p.intOrNull("index") ?: throw IllegalArgumentException("missing 'page.index'")
                    val page = Page(index, p.s("url") ?: "", p.s("imageUrl"))
                    if (page.imageUrl.isNullOrEmpty()) page.imageUrl = src.getImageUrl(page)
                    if (page.imageUrl.isNullOrEmpty()) throw IllegalArgumentException("missing page imageUrl")
                    src.hostImageRequest(page)
                } ?: GET(str("url"), src.headers)
                val file = File.createTempFile("img", ".bin", downloadsDir())
                val token = req.longOrNull("progress")
                try {
                    src.client.newCall(request).awaitSuccess().use { res ->
                        val total = res.body.contentLength()
                        val body = res.body.source()
                        file.sink().buffer().use { out ->
                            copyDownloadCapped(body, out, total, MAX_DOWNLOAD_BYTES) { pct ->
                                if (token != null) Protocol.send("""{"progress":$token,"pct":$pct}""")
                            }
                        }
                    }
                } catch (e: Throwable) {
                    file.delete()
                    throw e
                }
                JsonPrimitive(file.path)
            }
            "setCookies" -> {
                val url = str("url").toHttpUrl()
                val cookies = (req["cookies"] as? JsonArray)?.map {
                    (it as? JsonPrimitive)?.takeIf { p -> p !is JsonNull }?.content
                        ?: throw IllegalArgumentException("invalid cookie value")
                } ?: throw IllegalArgumentException("missing 'cookies'")
                Injekt.get<NetworkHelper>().cookieJar.add(url, cookies)
                JsonPrimitive(true)
            }
            // A browser with this user agent passed the challenge, so use it for the site from now on.
            "setUserAgent" -> {
                Injekt.get<NetworkHelper>().userAgents.set(str("url").toHttpUrl().host, str("userAgent"))
                JsonPrimitive(true)
            }
            // The site refuses OkHttp even with the browser's cookies, so its requests go through a browser view.
            "browserOnly" -> {
                BrowserFetch.add(str("url").toHttpUrl().host)
                JsonPrimitive(true)
            }
            "settings" -> settingsOf(source())
            "setSetting" -> setSetting(source(), str("key"), req["value"] ?: JsonNull)
            "cookies" -> JsonArray(Injekt.get<NetworkHelper>().cookieJar.loadForRequest(str("url").toHttpUrl()).map { JsonPrimitive("${it.name}=${it.value}") })
            "clearCookies" -> {
                Injekt.get<NetworkHelper>().clearAll()
                JsonPrimitive(true)
            }
            "setDoh" -> {
                val url = req.s("url")?.trim().orEmpty()
                Injekt.get<NetworkHelper>().doh.endpoint = url.ifEmpty { null }
                JsonPrimitive(true)
            }
            "setDataSaver" -> {
                val ds = Injekt.get<NetworkHelper>().dataSaver
                ds.enabled = req.boolOrNull("enabled") ?: false
                ds.quality = (req.intOrNull("quality") ?: 65).coerceIn(40, 90)
                ds.proxyPrefix = req.s("proxy").orEmpty()
                ds.allowHttpProxy = req.boolOrNull("allowHttp") ?: false
                JsonPrimitive(true)
            }
            "setMangaDexAuth" -> {
                val auth = Injekt.get<NetworkHelper>().mangaDexAuth
                auth.set(req.s("accessToken").orEmpty(), req.longOrNull("expiresAt") ?: 0L)
                JsonPrimitive(true)
            }
            else -> throw IllegalArgumentException("unknown op")
        }
    }

    private fun readJar(jar: File): Triple<Set<String>, String, String?> = JarFile(jar, true).use { jf ->
        val signers = mutableSetOf<String>()
        val seenCerts = HashSet<java.security.cert.Certificate>()
        val buf = ByteArray(8192)
        for (entry in jf.entries()) {
            if (entry.isDirectory || entry.name.startsWith("META-INF/")) continue
            jf.getInputStream(entry).use { while (it.read(buf) >= 0) {} } // reading verifies the entry's digest
            val certs = extractSignerCerts(entry.codeSigners, entry.name)
            for (cert in certs) {
                if (seenCerts.add(cert)) signers += sha256(cert.encoded)
            }
        }
        val manifest = jf.getInputStream(jf.getEntry("AndroidManifest.xml") ?: throw IllegalArgumentException("no AndroidManifest.xml"))
            .use { it.readAllBytes().toString(Charsets.UTF_8) }
        val attrs = runCatching { jf.manifest?.mainAttributes }.getOrNull()
        val extLib = attrs?.getValue("Tachiyomi-Lib-Version")?.trim()?.takeIf { it.isNotEmpty() }
            ?: attrs?.getValue("Extension-Lib-Version")?.trim()?.takeIf { it.isNotEmpty() }
            ?: EXT_LIB_MANIFEST_RE.find(manifest)?.groupValues?.get(1)?.trim()?.takeIf { it.isNotEmpty() }
        Triple(signers, manifest, extLib)
    }

    private fun extLibWarning(extLib: String?): String? {
        if (extLib.isNullOrBlank()) return null
        val parts = extLib.split('.').mapNotNull { it.toIntOrNull() }
        if (parts.isEmpty()) return "Unknown extension lib version '$extLib'"
        val major = parts[0]
        val minor = parts.getOrElse(1) { 0 }
        return if (major > 1 || (major == 1 && minor >= 6)) {
            "Extension targets lib $extLib (KuroYomi host targets 1.4/1.5; some APIs may not work)"
        } else {
            null
        }
    }

    private fun inspect(jar: File): JsonObject {
        val (signers, manifest, extLib) = readJar(jar)
        val key = signers.singleOrNull() ?: throw SecurityException("expected one signing certificate, found ${signers.size}")
        val warning = extLibWarning(extLib)
        return buildJsonObject {
            put("key", key)
            put("pkg", PKG_RE.find(manifest)?.groupValues?.get(1) ?: throw IllegalArgumentException("no package in manifest"))
            put("version", VERSION_RE.find(manifest)?.groupValues?.get(1) ?: "0")
            put("name", LABEL_RE.find(manifest)?.groupValues?.get(1)?.removePrefix("Tachiyomi: "))
            if (extLib != null) put("extLibVersion", extLib)
            if (warning != null) put("extLibWarning", warning)
        }
    }

    /** Loads a jar after checking it's signed by [signingKey]. */
    private fun load(jar: File, signingKey: String): List<Source> {
        val (signers, manifest, extLib) = readJar(jar)
        extLibWarning(extLib)?.let { System.err.println("compat warning (${jar.name}): $it") }
        if (signers != setOf(signingKey.lowercase(Locale.ROOT))) throw SecurityException("signer $signers does not match $signingKey")
        val pkg = PKG_RE.find(manifest)?.groupValues?.get(1)
        val entry = ENTRY_RE.find(manifest)?.groupValues?.get(1)
            ?: throw IllegalArgumentException("no tachiyomi.extension.class in manifest")
        val classes = resolveEntryClasses(entry, pkg)
        // One class loader per jar, never closed. Fine while updates need a restart.
        val loader = URLClassLoader(arrayOf(jar.toURI().toURL()), Host::class.java.classLoader)
        val list = synchronized(instantiateLock) {
            classes.flatMap { name ->
                when (val obj = loader.loadClass(name).getDeclaredConstructor().newInstance()) {
                    is SourceFactory -> obj.createSources()
                    is Source -> listOf(obj)
                    else -> throw IllegalArgumentException("$name is not a Source")
                }
            }
        }
        list.forEach { sources[it.id.toString()] = it }
        return list
    }

    private fun sha256(b: ByteArray) =
        java.util.HexFormat.of().formatHex(MessageDigest.getInstance("SHA-256").digest(b))
}

private fun downloadsDir() = File(Application().cacheDir, "downloads").apply { mkdirs() }

private fun Source.toJson() = buildJsonObject {
    put("id", id.toString())
    put("name", name)
    put("lang", (this@toJson as? CatalogueSource)?.lang ?: "")
    put("supportsLatest", supportsLatest)
    (this@toJson as? HttpSource)?.let { put("baseUrl", it.baseUrl) }
}

private fun MangasPage.toJson() = buildJsonObject {
    put("mangas", JsonArray(mangas.map { it.toJson() }))
    put("hasNextPage", hasNextPage)
}

private fun SManga.toJson() = buildJsonObject {
    put("url", runCatching { url }.getOrNull())
    put("title", runCatching { title }.getOrNull())
    put("thumbnailUrl", thumbnail_url)
    put("artist", artist)
    put("author", author)
    put("description", description)
    put("genre", genre)
    put("status", status)
    put("updateStrategy", update_strategy.name)
    put("initialized", initialized)
    put("memo", memo)
}

private fun SChapter.toJson() = buildJsonObject {
    put("url", runCatching { url }.getOrNull())
    put("name", runCatching { name }.getOrNull())
    put("chapterNumber", chapter_number)
    put("scanlator", scanlator)
    put("dateUpload", date_upload)
    put("memo", memo)
}

private fun Page.toJson() = buildJsonObject {
    put("index", index)
    put("url", url)
    put("imageUrl", imageUrl)
}

internal const val MAX_DOWNLOAD_BYTES: Long = 64L * 1024 * 1024

internal fun isWvEvent(obj: JsonObject): Boolean = obj["wvEvent"] != null && obj["wvEvent"] !is JsonNull

internal fun isHttpUrl(url: String): Boolean =
    url.startsWith("http://", ignoreCase = true) || url.startsWith("https://", ignoreCase = true)

internal fun resolveHttpUrl(baseUrl: String, url: String): String =
    if (isHttpUrl(url)) url else baseUrl.trimEnd('/') + "/" + url.trimStart('/')

internal fun copyDownloadCapped(
    source: okio.BufferedSource,
    out: okio.BufferedSink,
    total: Long,
    maxBytes: Long = MAX_DOWNLOAD_BYTES,
    onProgress: (Int) -> Unit = {},
): Long {
    if (total > maxBytes) throw IOException("download size $total exceeds cap $maxBytes")
    val chunk = okio.Buffer()
    var done = 0L
    var shown = -1
    while (true) {
        val read = source.read(chunk, 65536)
        if (read < 0) break
        done += read
        if (done > maxBytes) throw IOException("download exceeded cap $maxBytes bytes")
        out.write(chunk, chunk.size)
        // Without a length there's no percent.
        val pct = if (total > 0) (done * 100 / total).toInt().coerceAtMost(100) else -1
        if (pct != shown && pct >= 0) {
            shown = pct
            onProgress(pct)
        }
    }
    return done
}

internal fun extractSignerCerts(codeSigners: Array<CodeSigner>?, entryName: String): List<Certificate> {
    if (codeSigners.isNullOrEmpty()) throw SecurityException("unsigned entry $entryName")
    return codeSigners.map {
        it.signerCertPath.certificates.firstOrNull()
            ?: throw SecurityException("empty signer certificate chain for $entryName")
    }
}

internal fun resolveEntryClasses(entry: String, pkg: String?): List<String> =
    entry.split(';').mapNotNull { raw ->
        val trimmed = raw.trim()
        if (trimmed.isEmpty()) return@mapNotNull null
        if (trimmed.startsWith(".")) {
            val p = pkg?.takeIf { it.isNotBlank() }
                ?: throw IllegalArgumentException("no package in manifest for relative class $trimmed")
            p + trimmed
        } else {
            trimmed
        }
    }

internal fun JsonObject.s(k: String) = (this[k] as? JsonPrimitive)?.takeIf { it !is JsonNull }?.content
private fun JsonObject.intOrNull(k: String) = (this[k] as? JsonPrimitive)?.takeIf { it !is JsonNull }?.intOrNull
private fun JsonObject.longOrNull(k: String) = (this[k] as? JsonPrimitive)?.takeIf { it !is JsonNull }?.longOrNull
private fun JsonObject.floatOrNull(k: String) = (this[k] as? JsonPrimitive)?.takeIf { it !is JsonNull }?.floatOrNull
private fun JsonObject.boolOrNull(k: String) = (this[k] as? JsonPrimitive)?.takeIf { it !is JsonNull }?.booleanOrNull

private fun mangaFrom(o: JsonObject) = SManga.create().apply {
    url = o.s("url") ?: throw IllegalArgumentException("manga.url")
    title = o.s("title") ?: ""
    thumbnail_url = o.s("thumbnailUrl")
    artist = o.s("artist")
    author = o.s("author")
    description = o.s("description")
    genre = o.s("genre")
    status = o.intOrNull("status") ?: 0
    update_strategy = o.s("updateStrategy")?.let(UpdateStrategy::valueOf) ?: UpdateStrategy.ALWAYS_UPDATE
    initialized = o.boolOrNull("initialized") ?: false
    (o["memo"] as? JsonObject)?.let { memo = it }
}

private fun chapterFrom(o: JsonObject) = SChapter.create().apply {
    url = o.s("url") ?: throw IllegalArgumentException("chapter.url")
    name = o.s("name") ?: ""
    chapter_number = o.floatOrNull("chapterNumber") ?: -1f
    scanlator = o.s("scanlator")
    date_upload = o.longOrNull("dateUpload") ?: 0
    (o["memo"] as? JsonObject)?.let { memo = it }
}

internal fun otherApostrophe(query: String) = when {
    '\'' in query -> query.replace('\'', '\u2019')
    '\u2019' in query -> query.replace('\u2019', '\'')
    else -> null
}

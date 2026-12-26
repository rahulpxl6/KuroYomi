@file:JvmName("RequestsKt")

package eu.kanade.tachiyomi.network

import uy.kohesive.injekt.Injekt
import uy.kohesive.injekt.api.get
import android.content.Context
import okhttp3.CacheControl
import okhttp3.Headers
import okhttp3.HttpUrl
import okhttp3.HttpUrl.Companion.toHttpUrl
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import okhttp3.Request
import okhttp3.RequestBody
import okhttp3.Cache
import okhttp3.OkHttpClient
import java.io.File
import java.util.concurrent.TimeUnit

private val DEFAULT_CACHE_CONTROL = CacheControl.Builder().maxAge(10, TimeUnit.MINUTES).build()
private val DEFAULT_HEADERS = Headers.Builder().build()
private val DEFAULT_BODY: RequestBody = okhttp3.FormBody.Builder().build()

fun GET(url: String, headers: Headers = DEFAULT_HEADERS, cache: CacheControl = DEFAULT_CACHE_CONTROL): Request =
    GET(url.toHttpUrl(), headers, cache)

fun GET(url: HttpUrl, headers: Headers = DEFAULT_HEADERS, cache: CacheControl = DEFAULT_CACHE_CONTROL): Request =
    Request.Builder().url(url).headers(headers).cacheControl(cache).build()

fun POST(
    url: String,
    headers: Headers = DEFAULT_HEADERS,
    body: RequestBody = DEFAULT_BODY,
    cache: CacheControl = DEFAULT_CACHE_CONTROL,
): Request = Request.Builder().url(url).post(body).headers(headers).cacheControl(cache).build()

class HttpException(val code: Int) : IllegalStateException("HTTP error $code")

class NetworkHelper(context: Context) {
    /** Every extension builds its client from this one, so a solved challenge works for all of them. */
    val cookieJar = HostCookieJar(File(context.filesDir, "cookies.txt"))

    /** cf_clearance only works with the user agent that earned it. */
    val userAgents = UserAgentOverrides(File(context.filesDir, "useragents.txt"))

    val doh = DynamicDohDns()
    val dataSaver = DataSaverInterceptor()
    val mangaDexAuth = MangaDexAuthInterceptor()
    private val httpCache = Cache(File(context.cacheDir, "network"), 5L * 1024 * 1024)

    // keiyoushi's shared code looks for these three interceptors by name and adds its own gzip and brotli handling.
    val client: OkHttpClient = OkHttpClient.Builder()
        .connectTimeout(30, TimeUnit.SECONDS)
        .readTimeout(30, TimeUnit.SECONDS)
        .callTimeout(2, TimeUnit.MINUTES)
        .dns(doh)
        .cache(httpCache)
        .addInterceptor(UncaughtExceptionInterceptor())
        .addInterceptor(UserAgentInterceptor())
        .addInterceptor(dataSaver)
        .addInterceptor(CloudflareInterceptor())
        .addNetworkInterceptor(userAgents) // last, so it wins over whatever the extension set
        .addNetworkInterceptor(mangaDexAuth)
        .cookieJar(cookieJar)
        .build()

    fun clearAll() {
        cookieJar.clear()
        userAgents.clear()
        runCatching { httpCache.evictAll() }
    }

    companion object {
        const val USER_AGENT =
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/142.0.0.0 Safari/537.36"
    }
}

/** Rethrows other exceptions as IOException so OkHttp reports them instead of crashing its thread. keiyoushi checks for it by name. */
class UncaughtExceptionInterceptor : okhttp3.Interceptor {
    override fun intercept(chain: okhttp3.Interceptor.Chain): okhttp3.Response = try {
        chain.proceed(chain.request())
    } catch (e: Exception) {
        throw if (e is java.io.IOException) e else java.io.IOException(e)
    }
}

class UserAgentInterceptor : okhttp3.Interceptor {
    override fun intercept(chain: okhttp3.Interceptor.Chain): okhttp3.Response {
        val req = chain.request()
        if (!req.header("User-Agent").isNullOrEmpty()) return chain.proceed(req)
        return chain.proceed(req.newBuilder().removeHeader("User-Agent").addHeader("User-Agent", NetworkHelper.USER_AGENT).build())
    }
}

/** Attaches the renewed MangaDex OAuth Bearer token strictly on direct HTTPS calls to api.mangadex.org:443. */
class MangaDexAuthInterceptor : okhttp3.Interceptor {
    private data class AuthState(val token: String, val expiresAtMs: Long)

    @Volatile
    private var state: AuthState = AuthState("", 0L)

    fun set(token: String, expiresAt: Long) {
        val clean = token.trim()
        state = if (clean.isEmpty()) AuthState("", 0L) else AuthState(clean, expiresAt)
    }

    override fun intercept(chain: okhttp3.Interceptor.Chain): okhttp3.Response {
        val req = chain.request()
        val snap = state
        if (snap.token.isEmpty()
            || (snap.expiresAtMs > 0L && System.currentTimeMillis() >= snap.expiresAtMs)
            || !req.url.scheme.equals("https", ignoreCase = true)
            || !req.url.host.equals("api.mangadex.org", ignoreCase = true)
            || req.url.port != 443
            || !req.header("Authorization").isNullOrEmpty()
        ) {
            return chain.proceed(req)
        }
        return chain.proceed(req.newBuilder().header("Authorization", "Bearer ${snap.token}").build())
    }
}

/** Remembers the user agent that passed a site's challenge (Byparr picks its own) and uses it for the site and its subdomains. */
class UserAgentOverrides(private val file: File) : okhttp3.Interceptor {
    private val byHost = java.util.concurrent.ConcurrentHashMap<String, String>()

    init {
        if (file.exists()) {
            file.readLines().forEach { line ->
                val (host, ua) = line.split('\t', limit = 2).takeIf { it.size == 2 } ?: return@forEach
                byHost[host] = ua
            }
        }
    }

    fun set(host: String, userAgent: String) {
        byHost[host] = userAgent
        val tmp = File(file.path + ".tmp")
        tmp.writeText(byHost.entries.joinToString("") { "${it.key}\t${it.value}\n" })
        java.nio.file.Files.move(tmp.toPath(), file.toPath(), java.nio.file.StandardCopyOption.REPLACE_EXISTING, java.nio.file.StandardCopyOption.ATOMIC_MOVE)
    }

    fun forHost(host: String): String? =
        generateSequence(host) { h -> h.substringAfter('.', "").takeIf { it.contains('.') } }.firstNotNullOfOrNull { byHost[it] }

    fun clear() {
        byHost.clear()
        runCatching { file.delete() }
    }

    override fun intercept(chain: okhttp3.Interceptor.Chain): okhttp3.Response {
        val req = chain.request()
        val ua = forHost(req.url.host) ?: return chain.proceed(req)
        return chain.proceed(req.newBuilder().header("User-Agent", ua).build())
    }
}

/** A Cloudflare challenge the app has to solve in a webview with exactly [userAgent], then send back the cookies. */
class CloudflareChallengeException(val url: String, val userAgent: String) :
    java.io.IOException("Cloudflare challenge at $url")

/** OkHttp can't pass for a browser whose user agent extensions don't recognise, so the browser makes the site's requests. */
private fun passedWithUnknownBrowser(host: String): Boolean {
    val ua = Injekt.get<NetworkHelper>().userAgents.forHost(host) ?: return false
    return !Regex("Chrome/|Chromium/|Firefox/|\\((iPhone|iPad|iPod|Macintosh);").containsMatchIn(ua)
}

/** Reports a Cloudflare challenge page instead of handing its HTML to the extension. */
class CloudflareInterceptor : okhttp3.Interceptor {
    override fun intercept(chain: okhttp3.Interceptor.Chain): okhttp3.Response {
        val req = chain.request()
        if (BrowserFetch.handles(req.url.host) || passedWithUnknownBrowser(req.url.host)) return BrowserFetch.fetch(req)
        val res = chain.proceed(req)
        if (res.code in setOf(403, 503) && res.header("Server").orEmpty().startsWith("cloudflare") &&
            (res.header("cf-mitigated") == "challenge" || res.header("Content-Type").orEmpty().startsWith("text/html"))
        ) {
            res.close()
            val ua = Injekt.get<NetworkHelper>().userAgents.forHost(req.url.host) ?: req.header("User-Agent") ?: NetworkHelper.USER_AGENT
            throw CloudflareChallengeException(req.url.toString(), ua)
        }
        return res
    }
}

/** Cookies saved to [file] through a temp file, so a crash can't cut it short. */
class HostCookieJar(private val file: File) : okhttp3.CookieJar {
    private val cookies = LinkedHashMap<String, okhttp3.Cookie>()

    init {
        if (file.exists()) {
            file.readLines().forEach { line ->
                val (url, raw) = line.split('\t', limit = 2).takeIf { it.size == 2 } ?: return@forEach
                val u = url.toHttpUrlOrNull() ?: return@forEach
                okhttp3.Cookie.parse(u, raw)?.let { cookies[key(it)] = it }
            }
        }
    }

    private fun key(c: okhttp3.Cookie) = "${c.name}|${c.domain}|${c.path}"

    @Synchronized
    override fun saveFromResponse(url: HttpUrl, cookies: List<okhttp3.Cookie>) {
        cookies.forEach { this.cookies[key(it)] = it }
        persist()
        yomi.host.WebViews.cookiesStored(url.toString(), cookies.map { it.toString() })
    }

    @Synchronized
    override fun loadForRequest(url: HttpUrl): List<okhttp3.Cookie> {
        val now = System.currentTimeMillis()
        cookies.values.removeIf { it.expiresAt < now }
        return cookies.values.filter { it.matches(url) }
    }

    /** Takes Set-Cookie values from the app's webview. */
    fun add(url: HttpUrl, setCookies: List<String>) =
        saveFromResponse(url, setCookies.map { okhttp3.Cookie.parse(url, it) ?: throw IllegalArgumentException("bad cookie: $it") })

    @Synchronized
    fun clear() {
        cookies.clear()
        runCatching { file.delete() }
    }

    @Synchronized
    fun flush() {
        if (cookies.isNotEmpty()) {
            runCatching { persist() }
        }
    }

    private fun persist() {
        val tmp = File(file.path + ".tmp")
        tmp.writeText(
            cookies.values.filter { it.persistent && it.expiresAt > System.currentTimeMillis() }
                .joinToString("") { "${if (it.secure) "https" else "http"}://${it.domain}${it.path}\t$it\n" },
        )
        java.nio.file.Files.move(tmp.toPath(), file.toPath(), java.nio.file.StandardCopyOption.REPLACE_EXISTING, java.nio.file.StandardCopyOption.ATOMIC_MOVE)
    }
}

class DynamicDohDns : okhttp3.Dns {
    @Volatile
    var endpoint: String? = null
    private val resolverClient: OkHttpClient by lazy {
        OkHttpClient.Builder()
            .connectTimeout(5, TimeUnit.SECONDS)
            .readTimeout(5, TimeUnit.SECONDS)
            .build()
    }
    private val answerRe = Regex(""""data"\s*:\s*"([0-9a-fA-F:.]+)"""")

    override fun lookup(hostname: String): List<java.net.InetAddress> {
        val url = endpoint?.takeIf { it.startsWith("https://") } ?: return okhttp3.Dns.SYSTEM.lookup(hostname)
        if (hostname == "localhost" || hostname.startsWith("127.") || hostname == "::1") {
            return okhttp3.Dns.SYSTEM.lookup(hostname)
        }
        return runCatching {
            val sep = if ('?' in url) '&' else '?'
            val req = Request.Builder()
                .url("$url${sep}name=${java.net.URLEncoder.encode(hostname, "UTF-8")}&type=A")
                .header("Accept", "application/dns-json")
                .build()
            resolverClient.newCall(req).execute().use { res ->
                if (!res.isSuccessful) return okhttp3.Dns.SYSTEM.lookup(hostname)
                val body = res.body.string()
                val ips = answerRe.findAll(body)
                    .mapNotNull { runCatching { java.net.InetAddress.getByName(it.groupValues[1]) }.getOrNull() }
                    .toList()
                ips.ifEmpty { okhttp3.Dns.SYSTEM.lookup(hostname) }
            }
        }.getOrElse { okhttp3.Dns.SYSTEM.lookup(hostname) }
    }
}

class DataSaverInterceptor : okhttp3.Interceptor {
    @Volatile
    var enabled: Boolean = false
    @Volatile
    var quality: Int = 65
    @Volatile
    var proxyPrefix: String = ""
    @Volatile
    var allowHttpProxy: Boolean = false

    private fun isLoopback(host: String): Boolean {
        val h = host.lowercase(java.util.Locale.ROOT)
        return h == "localhost" || h.startsWith("127.") || h == "::1"
    }

    internal fun buildProxyRequest(req: Request): Request? {
        if (!enabled || req.method != "GET") return null
        if (isLoopback(req.url.host)) return null
        val accept = req.header("Accept").orEmpty().lowercase(java.util.Locale.ROOT)
        val path = req.url.encodedPath.lowercase(java.util.Locale.ROOT)
        val looksImage = accept.contains("image/") ||
            path.endsWith(".jpg") || path.endsWith(".jpeg") || path.endsWith(".png") ||
            path.endsWith(".webp") || path.endsWith(".avif") || path.endsWith(".jxl") ||
            path.endsWith(".gif") || path.endsWith(".bmp")
        if (!looksImage) return null
        val prefix = proxyPrefix.trim()
        if (prefix.isEmpty()) return null
        val lowerPrefix = prefix.lowercase(java.util.Locale.ROOT)
        val schemeOk = lowerPrefix.startsWith("https://") || (allowHttpProxy && lowerPrefix.startsWith("http://"))
        if (!schemeOk) return null
        val target = req.url.toString()
        if (target.startsWith(prefix)) return null
        val encoded = java.net.URLEncoder.encode(target, "UTF-8")
        val q = quality.coerceIn(40, 90).toString()
        val rewritten = if (prefix.contains("{url}")) {
            prefix.replace("{url}", encoded).replace("{q}", q)
        } else {
            val sep = if (prefix.contains('?')) '&' else '?'
            "$prefix${sep}url=$encoded&q=$q&output=webp"
        }
        val rewrittenUrl = rewritten.toHttpUrlOrNull() ?: return null
        if (rewrittenUrl.scheme != "https" && !(allowHttpProxy && rewrittenUrl.scheme == "http")) return null
        val builder = req.newBuilder().url(rewrittenUrl)
        val sameOrigin = rewrittenUrl.scheme == req.url.scheme &&
            rewrittenUrl.host.equals(req.url.host, ignoreCase = true) &&
            rewrittenUrl.port == req.url.port
        if (!sameOrigin) {
            builder
                .removeHeader("Cookie")
                .removeHeader("Authorization")
                .removeHeader("Proxy-Authorization")
                .removeHeader("Referer")
        }
        return builder.build()
    }

    override fun intercept(chain: okhttp3.Interceptor.Chain): okhttp3.Response {
        val req = chain.request()
        val next = buildProxyRequest(req) ?: return chain.proceed(req)
        return runCatching {
            val res = chain.proceed(next)
            if (res.isSuccessful) res else {
                res.close()
                chain.proceed(req)
            }
        }.getOrElse { chain.proceed(req) }
    }
}

class JavaScriptEngine(context: Context) {
    // No JS engine bundled. Rhino (about 1.3 MB) if an extension ever needs evaluate().
    suspend fun <T> evaluate(script: String): T =
        throw UnsupportedOperationException("JavaScriptEngine is not available in this host")
}

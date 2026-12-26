@file:JvmName("RequestsKt")

package eu.kanade.tachiyomi.network

import uy.kohesive.injekt.Injekt
import uy.kohesive.injekt.api.get
import android.content.Context
import kotlinx.coroutines.asCoroutineDispatcher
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

    // keiyoushi's shared code looks for these three interceptors by name; CompressionInterceptor handles br/zstd/gzip.
    val client: OkHttpClient = OkHttpClient.Builder()
        .connectTimeout(30, TimeUnit.SECONDS)
        .readTimeout(30, TimeUnit.SECONDS)
        .callTimeout(2, TimeUnit.MINUTES)
        .dns(doh)
        .cache(httpCache)
        .addInterceptor(UncaughtExceptionInterceptor())
        .addInterceptor(UserAgentInterceptor())
        .addInterceptor(RangeSafeCompressionInterceptor(okhttp3.brotli.Brotli, okhttp3.zstd.Zstd, okhttp3.Gzip))
        .addInterceptor(dataSaver)
        .addInterceptor(CloudflareInterceptor())
        .addNetworkInterceptor(RateLimitInterceptor())
        .addNetworkInterceptor(userAgents) // last, so it wins over whatever the extension set
        .addNetworkInterceptor(mangaDexAuth)
        .cookieJar(cookieJar)
        .build()

    /** Matches Mihon's NetworkHelper API for extensions referencing network.cloudflareClient. */
    val cloudflareClient: OkHttpClient get() = client

    /** Matches Mihon's NetworkHelper API for extensions querying the default User-Agent string. */
    fun defaultUserAgentProvider(): String = USER_AGENT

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
        val h = hostname.lowercase(java.util.Locale.ROOT)
        if (h == "localhost" || h.startsWith("127.") || h == "::1") {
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

/** CompressionInterceptor wrapper matching BridgeInterceptor's safeguard: never request compressed bytes for Range requests. */
class RangeSafeCompressionInterceptor(
    vararg algorithms: okhttp3.CompressionInterceptor.DecompressionAlgorithm,
) : okhttp3.Interceptor {
    private val delegate = okhttp3.CompressionInterceptor(*algorithms)

    override fun intercept(chain: okhttp3.Interceptor.Chain): okhttp3.Response {
        val req = chain.request()
        if (req.header("Range") != null && req.header("Accept-Encoding") == null) {
            return chain.proceed(req)
        }
        return delegate.intercept(chain)
    }
}

/** Per-host sliding-window rate limiter protecting origins from bursts during library updates. */
class RateLimitInterceptor(
    private val maxRequests: Int = 6,
    private val windowMs: Long = 1_000L,
) : okhttp3.Interceptor {
    private class HostWindow {
        val timestamps = ArrayDeque<Long>()
    }

    private val windows = java.util.concurrent.ConcurrentHashMap<String, HostWindow>()

    override fun intercept(chain: okhttp3.Interceptor.Chain): okhttp3.Response {
        val host = chain.request().url.host.lowercase(java.util.Locale.ROOT)
        if (host == "localhost" || host.startsWith("127.") || host == "::1") {
            return chain.proceed(chain.request())
        }
        if (windows.size > 512) {
            val cutoff = System.nanoTime() - windowMs * 1_000_000L * 4
            windows.entries.removeIf { (_, w) -> synchronized(w) { w.timestamps.isEmpty() || w.timestamps.last() < cutoff } }
        }
        val window = windows.computeIfAbsent(host) { HostWindow() }
        val windowNs = windowMs * 1_000_000L
        while (true) {
            if (chain.call().isCanceled()) throw java.io.IOException("Canceled")
            val sleepMs = synchronized(window) {
                val now = System.nanoTime()
                while (window.timestamps.isNotEmpty() && now - window.timestamps.first() >= windowNs) {
                    window.timestamps.removeFirst()
                }
                if (window.timestamps.size < maxRequests) {
                    window.timestamps.addLast(now)
                    0L
                } else {
                    val waitNs = windowNs - (now - window.timestamps.first())
                    ((waitNs + 999_999L) / 1_000_000L).coerceIn(1L, windowMs)
                }
            }
            if (sleepMs == 0L) break
            var remaining = sleepMs
            while (remaining > 0L) {
                if (chain.call().isCanceled()) throw java.io.IOException("Canceled")
                val step = remaining.coerceAtMost(50L)
                try {
                    Thread.sleep(step)
                } catch (e: InterruptedException) {
                    Thread.currentThread().interrupt()
                    throw java.io.IOException("Interrupted while waiting for rate limit", e)
                }
                remaining -= step
            }
        }
        return chain.proceed(chain.request())
    }
}

class JavaScriptEngine(private val context: Context) {
    /** Evaluates JS via bundled quickjs-kt with memory, stack, timeout, cancellation, and cycle guards. */
    suspend fun <T> evaluate(script: String): T = evaluateWithTimeout(script, EVAL_TIMEOUT_MS)

    @Suppress("UNCHECKED_CAST")
    internal suspend fun <T> evaluateWithTimeout(script: String, timeoutMs: Long): T = kotlinx.coroutines.withContext(kotlinx.coroutines.Dispatchers.IO) {
        var pool: java.util.concurrent.ExecutorService? = null
        var dispatcher: kotlinx.coroutines.ExecutorCoroutineDispatcher? = null
        var js: com.dokar.quickjs.QuickJs? = null
        var timer: java.util.concurrent.ScheduledExecutorService? = null
        var cancelHandle: kotlinx.coroutines.DisposableHandle? = null
        var timeoutFuture: java.util.concurrent.ScheduledFuture<*>? = null
        try {
            val exec = java.util.concurrent.Executors.newSingleThreadExecutor {
                Thread(it, "js-engine").apply { isDaemon = true }
            }
            pool = exec
            val disp = exec.asCoroutineDispatcher()
            dispatcher = disp
            val engine = com.dokar.quickjs.QuickJs.create(disp)
            js = engine
            engine.memoryLimit = 32L * 1024 * 1024
            engine.maxStackSize = 512L * 1024
            engine.evaluationTimeoutMillis = timeoutMs
            val sched = java.util.concurrent.Executors.newSingleThreadScheduledExecutor {
                Thread(it, "js-watchdog").apply { isDaemon = true }
            }
            timer = sched
            cancelHandle = kotlinx.coroutines.currentCoroutineContext()[kotlinx.coroutines.Job]?.invokeOnCompletion {
                if (it != null) runCatching { engine.interruptEvaluation() }
            }
            timeoutFuture = sched.schedule({ runCatching { engine.interruptEvaluation() } }, timeoutMs, TimeUnit.MILLISECONDS)
            val raw = engine.evaluate<Any?>(script, "eval.js", false)
            val seen = java.util.Collections.newSetFromMap(java.util.IdentityHashMap<Any, Boolean>())
            stripCycles(raw, seen) as T
        } finally {
            timeoutFuture?.cancel(false)
            cancelHandle?.dispose()
            timer?.shutdownNow()
            runCatching { js?.close() }
            runCatching { dispatcher?.close() }
            pool?.shutdownNow()
        }
    }

    private fun stripCycles(value: Any?, seen: MutableSet<Any>): Any? {
        if (value == null) return null
        return when (value) {
            is List<*> -> {
                if (!seen.add(value)) return null
                try { value.map { stripCycles(it, seen) } } finally { seen.remove(value) }
            }
            is Map<*, *> -> {
                if (!seen.add(value)) return null
                try { value.entries.associate { (k, v) -> k to stripCycles(v, seen) } } finally { seen.remove(value) }
            }
            is Array<*> -> {
                if (!seen.add(value)) return null
                try { Array(value.size) { i -> stripCycles(value[i], seen) } } finally { seen.remove(value) }
            }
            else -> value
        }
    }

    companion object {
        const val EVAL_TIMEOUT_MS = 5_000L
    }
}

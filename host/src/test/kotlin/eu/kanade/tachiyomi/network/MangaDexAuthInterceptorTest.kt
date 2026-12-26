package eu.kanade.tachiyomi.network

import okhttp3.Interceptor
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Protocol
import okhttp3.Request
import okhttp3.Response
import okhttp3.ResponseBody.Companion.toResponseBody
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertNull
import org.junit.jupiter.api.Test

class MangaDexAuthInterceptorTest {
    private fun run(interceptor: MangaDexAuthInterceptor, req: Request): Request {
        var sent: Request? = null
        val client = OkHttpClient.Builder()
            .addInterceptor(interceptor)
            .addInterceptor(Interceptor { chain ->
                sent = chain.request()
                Response.Builder()
                    .request(chain.request())
                    .protocol(Protocol.HTTP_1_1)
                    .code(200)
                    .message("OK")
                    .body("{}".toResponseBody("application/json".toMediaType()))
                    .build()
            })
            .build()
        client.newCall(req).execute().close()
        return sent!!
    }

    @Test
    fun attachesBearerStrictlyToDirectHttpsMangaDexApiAndRespectsExpiry() {
        val interceptor = MangaDexAuthInterceptor()
        val future = System.currentTimeMillis() + 60_000L
        interceptor.set("tok_md_123", future)

        val apiReq = run(interceptor, Request.Builder().url("https://api.mangadex.org/manga").build())
        assertEquals("Bearer tok_md_123", apiReq.header("Authorization"))

        // Never leak token over plain HTTP, CDN hosts, lookalike domains, or override existing header.
        for (url in listOf(
            "http://api.mangadex.org/manga",
            "https://api.mangadex.org:8443/manga",
            "https://uploads.mangadex.org/covers/a/b.jpg",
            "https://api.mangadex.org.evil.example/manga",
        )) {
            assertNull(run(interceptor, Request.Builder().url(url).build()).header("Authorization"), "leaked to $url")
        }
        val existing = run(
            interceptor,
            Request.Builder().url("https://api.mangadex.org/manga").header("Authorization", "Bearer custom").build(),
        )
        assertEquals("Bearer custom", existing.header("Authorization"))

        // Expired token must not be sent.
        interceptor.set("tok_expired", System.currentTimeMillis() - 1000L)
        assertNull(run(interceptor, Request.Builder().url("https://api.mangadex.org/manga").build()).header("Authorization"))

        // Clearing token stops attachment.
        interceptor.set("   ", 0L)
        assertNull(run(interceptor, Request.Builder().url("https://api.mangadex.org/manga").build()).header("Authorization"))
    }
}

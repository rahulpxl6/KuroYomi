package eu.kanade.tachiyomi.network

import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.async
import kotlinx.coroutines.runBlocking
import okhttp3.Call
import okhttp3.Callback
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Protocol
import okhttp3.Request
import okhttp3.Response
import okhttp3.ResponseBody
import okhttp3.ResponseBody.Companion.toResponseBody
import okio.Buffer
import okio.BufferedSource
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertThrows
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test
import java.io.IOException
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean

class OkHttpExtensionsTest {
    private class TrackingBody(private val closed: AtomicBoolean) : ResponseBody() {
        override fun contentType() = "text/plain".toMediaType()
        override fun contentLength() = 2L
        override fun source(): BufferedSource = Buffer().writeUtf8("ok")
        override fun close() {
            closed.set(true)
            super.close()
        }
    }

    private fun fakeResponse(req: Request, code: Int, closed: AtomicBoolean): Response =
        Response.Builder()
            .request(req)
            .protocol(Protocol.HTTP_1_1)
            .code(code)
            .message(if (code == 200) "OK" else "Error")
            .body(TrackingBody(closed))
            .build()

    @Test
    fun awaitReturnsResponseAndAwaitSuccessThrowsAndClosesOnNon2xx() = runBlocking {
        val req = Request.Builder().url("https://example.test/ok").build()
        val okClosed = AtomicBoolean(false)
        val okClient = OkHttpClient.Builder()
            .addInterceptor { fakeResponse(req, 200, okClosed) }
            .build()
        okClient.newCall(req).await().use { res ->
            assertEquals(200, res.code)
            assertEquals("ok", res.body.string())
        }
        assertTrue(okClosed.get())

        val ok2Closed = AtomicBoolean(false)
        val ok2Client = OkHttpClient.Builder()
            .addInterceptor { fakeResponse(req, 200, ok2Closed) }
            .build()
        ok2Client.newCall(req).awaitSuccess().use { res ->
            assertEquals(200, res.code)
            assertEquals("ok", res.body.string())
        }
        assertTrue(ok2Closed.get())

        val errClosed = AtomicBoolean(false)
        val errClient = OkHttpClient.Builder()
            .addInterceptor { fakeResponse(req, 404, errClosed) }
            .build()
        val ex = assertThrows(HttpException::class.java) {
            runBlocking { errClient.newCall(req).awaitSuccess() }
        }
        assertEquals(404, ex.code)
        assertTrue(errClosed.get(), "awaitSuccess must close non-2xx response body")
    }

    @Test
    fun awaitPropagatesIOException() {
        val req = Request.Builder().url("https://example.test/fail").build()
        val failClient = OkHttpClient.Builder()
            .addInterceptor { throw IOException("network down") }
            .build()
        val ex = assertThrows(IOException::class.java) {
            runBlocking { failClient.newCall(req).await() }
        }
        assertEquals("network down", ex.message)
    }

    @Test
    fun awaitCancelsCallAndClosesLateResponseOnCancellation() = runBlocking {
        val req = Request.Builder().url("https://example.test/cancel").build()
        val cancelled = AtomicBoolean(false)
        val bodyClosed = AtomicBoolean(false)
        val enqueued = CountDownLatch(1)
        var capturedCb: Callback? = null
        val call = object : Call {
            private val isCanceledFlag = AtomicBoolean(false)
            override fun request(): Request = req
            override fun execute(): Response = throw UnsupportedOperationException()
            override fun enqueue(responseCallback: Callback) {
                capturedCb = responseCallback
                enqueued.countDown()
            }
            override fun cancel() {
                isCanceledFlag.set(true)
                cancelled.set(true)
            }
            override fun isExecuted() = enqueued.count == 0L
            override fun isCanceled() = isCanceledFlag.get()
            override fun timeout() = okio.Timeout.NONE
            override fun clone(): Call = this
            override fun addEventListener(eventListener: okhttp3.EventListener) {}
            override fun <T : Any> tag(type: kotlin.reflect.KClass<T>): T? = null
            override fun <T> tag(type: Class<out T>): T? = null
            override fun <T : Any> tag(type: kotlin.reflect.KClass<T>, computeIfAbsent: () -> T): T = computeIfAbsent()
            override fun <T : Any> tag(type: Class<T>, computeIfAbsent: () -> T): T = computeIfAbsent()
        }

        val job = async(kotlinx.coroutines.Dispatchers.Default) { call.await() }
        assertTrue(enqueued.await(2, TimeUnit.SECONDS))
        job.cancel(CancellationException("stop"))
        job.join()
        // Simulate OkHttp racing both onResponse and onFailure with cancellation after continuation cancelled.
        capturedCb!!.onResponse(call, fakeResponse(req, 200, bodyClosed))
        capturedCb.onFailure(call, IOException("canceled"))
        assertTrue(cancelled.get(), "cancel() must be invoked on coroutine cancellation")
        assertTrue(bodyClosed.get(), "late response body must be closed when continuation is cancelled")
    }

    @Test
    fun uncaughtAndUserAgentInterceptorsWork() {
        val uncaughtClient = OkHttpClient.Builder()
            .addInterceptor(UncaughtExceptionInterceptor())
            .addInterceptor { throw IllegalStateException("boom") }
            .build()
        val ioEx = assertThrows(IOException::class.java) {
            uncaughtClient.newCall(Request.Builder().url("https://example.test/").build()).execute()
        }
        assertTrue(ioEx.cause is IllegalStateException)

        val uaClient = OkHttpClient.Builder()
            .addInterceptor(UserAgentInterceptor())
            .addInterceptor { chain ->
                Response.Builder()
                    .request(chain.request())
                    .protocol(Protocol.HTTP_1_1)
                    .code(200)
                    .message("OK")
                    .body("".toResponseBody())
                    .build()
            }
            .build()
        uaClient.newCall(Request.Builder().url("https://example.test/").build()).execute().use { defaultUa ->
            assertEquals(NetworkHelper.USER_AGENT, defaultUa.request.header("User-Agent"))
        }
        uaClient.newCall(Request.Builder().url("https://example.test/").header("User-Agent", "Custom/2").build()).execute().use { customUa ->
            assertEquals("Custom/2", customUa.request.header("User-Agent"))
        }
    }
}

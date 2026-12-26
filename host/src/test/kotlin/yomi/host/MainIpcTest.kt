package yomi.host

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.jsonObject
import okio.Buffer
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertFalse
import org.junit.jupiter.api.Assertions.assertNull
import org.junit.jupiter.api.Assertions.assertThrows
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test
import java.io.IOException

class MainIpcTest {
    @Test
    fun wvEventChecksParsedKeyNotSubstring() {
        val search = Json.parseToJsonElement("""{"id":1,"op":"search","query":"\"wvEvent\""}""").jsonObject
        val nullEvent = Json.parseToJsonElement("""{"id":2,"wvEvent":null}""").jsonObject
        val realEvent = Json.parseToJsonElement("""{"wvEvent":"pageFinished","view":1,"url":"https://example.com"}""").jsonObject
        assertFalse(isWvEvent(search))
        assertFalse(isWvEvent(nullEvent))
        assertTrue(isWvEvent(realEvent))
    }

    @Test
    fun jsonNullIsDistinguishedFromString() {
        val obj = Json.parseToJsonElement("""{"a":null,"b":"hi","c":""}""").jsonObject
        assertNull(obj.s("a"))
        assertEquals("hi", obj.s("b"))
        assertEquals("", obj.s("c"))
        assertTrue(obj["a"] is JsonNull)
    }

    @Test
    fun httpUrlRequiresSchemeAndSlashes() {
        assertTrue(isHttpUrl("http://example.com/a"))
        assertTrue(isHttpUrl("HTTPS://example.com/a"))
        assertFalse(isHttpUrl("httpfoo://example.com"))
        assertFalse(isHttpUrl("javascript:alert(1)"))
        assertEquals("https://site.test/httpfoo/x", resolveHttpUrl("https://site.test/", "httpfoo/x"))
        assertEquals("https://cdn.test/p", resolveHttpUrl("https://site.test/", "https://cdn.test/p"))
    }

    @Test
    fun downloadCapRejectsOversizedDeclaredAndStreamedBodies() {
        val small = Buffer().writeUtf8("hello")
        val out = Buffer()
        assertEquals(5L, copyDownloadCapped(small, out, total = 5L, maxBytes = 10L))
        assertEquals("hello", out.readUtf8())

        assertThrows(IOException::class.java) {
            copyDownloadCapped(Buffer().writeUtf8("x"), Buffer(), total = 11L, maxBytes = 10L)
        }
        assertThrows(IOException::class.java) {
            copyDownloadCapped(Buffer().writeUtf8("0123456789!"), Buffer(), total = -1L, maxBytes = 10L)
        }
    }

    @Test
    fun emptySignersAndNullPkgAreRejected() {
        assertThrows(SecurityException::class.java) {
            extractSignerCerts(null, "classes.dex")
        }
        assertThrows(SecurityException::class.java) {
            extractSignerCerts(emptyArray(), "classes.dex")
        }
        assertThrows(IllegalArgumentException::class.java) {
            resolveEntryClasses(".MySource", null)
        }
        assertEquals(listOf("pkg.MySource", "other.Factory"), resolveEntryClasses(".MySource; other.Factory;", "pkg"))
    }

    @Test
    fun extLibWarningTargetsLegacyPre16() {
        assertNull(extLibWarning(null))
        assertNull(extLibWarning("1.6"))
        assertNull(extLibWarning("1.6.2"))
        assertNull(extLibWarning("2.0"))
        assertTrue(extLibWarning("1.4")!!.contains("legacy"))
        assertTrue(extLibWarning("1.5.3")!!.contains("legacy"))
        assertTrue(extLibWarning("0.9")!!.contains("legacy"))
        assertTrue(extLibWarning("abc")!!.contains("Unknown"))
    }

    @Test
    fun downloadCapRespectsCancellationHook() {
        assertThrows(IllegalStateException::class.java) {
            copyDownloadCapped(
                Buffer().writeUtf8("abcdef"),
                Buffer(),
                total = 6L,
                maxBytes = 10L,
                checkActive = { throw IllegalStateException("cancelled") },
            )
        }
    }

    @Test
    fun interceptTempFileStreamsAndDeduplicatesContentType() {
        val dir = java.nio.file.Files.createTempDirectory("yomi-wv-test").toFile()
        try {
            val file = WebViews.writeInterceptFile("hello world".byteInputStream(), dir, maxBytes = 64L)!!
            assertEquals("hello world", file.readText())
            file.delete()

            val over = WebViews.writeInterceptFile("0123456789!".byteInputStream(), dir, maxBytes = 5L)
            assertNull(over)
            assertTrue(dir.listFiles().isNullOrEmpty(), "oversized temp file must be deleted")

            val merged = WebViews.mergeInterceptHeaders(mapOf("content-type" to "image/webp"), "text/plain")
            assertEquals(1, merged.keys.count { it.equals("content-type", ignoreCase = true) })
            assertEquals("image/webp", merged["content-type"])

            val added = WebViews.mergeInterceptHeaders(mapOf("X-Test" to "1"), "image/png")
            assertEquals("image/png", added["Content-Type"])
        } finally {
            dir.deleteRecursively()
        }
    }
}

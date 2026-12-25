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
}

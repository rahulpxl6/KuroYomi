package org.chromium.support_lib_glue

import android.webkit.WebView
import java.lang.reflect.InvocationHandler

/** Chromium's support-library glue, which AndroidX WebKit looks up by reflection. Handles document-start scripts and web message listeners. */
object SupportLibReflectionUtil {
    private val FEATURES = arrayOf("DOCUMENT_START_SCRIPT:1", "WEB_MESSAGE_LISTENER", "WEB_MESSAGE_ARRAY_BUFFER")

    @JvmStatic
    fun createWebViewProviderFactory(): InvocationHandler = InvocationHandler { proxy, m, args ->
        when (m.name) {
            "getSupportedFeatures" -> FEATURES.copyOf()
            "createWebView" -> {
                val view = args?.getOrNull(0) as? WebView
                    ?: throw IllegalArgumentException("WebView support library: createWebView expected WebView")
                provider(view)
            }
            else -> common(proxy, m.name, args)
        }
    }

    private fun provider(view: WebView) = InvocationHandler { proxy, m, args ->
        when (m.name) {
            "addDocumentStartJavaScript" -> {
                val script = args?.getOrNull(0) as? String ?: return@InvocationHandler null
                val rules = (args.getOrNull(1) as? Array<*>)?.filterIsInstance<String>().orEmpty()
                view.addDocumentStartScript(script, rules)
                // The desktop view can't remove scripts, so they stay for the view's life.
                InvocationHandler { p, mm, a -> if (mm.name == "remove") null else common(p, mm.name, a) }
            }
            "addWebMessageListener" -> {
                val name = args?.getOrNull(0) as? String ?: return@InvocationHandler null
                val rules = (args.getOrNull(1) as? Array<*>)?.filterIsInstance<String>().orEmpty()
                val handler = args.getOrNull(2) as? InvocationHandler ?: return@InvocationHandler null
                view.addMessageListener(name, rules, handler)
                null
            }
            "removeWebMessageListener" -> {
                val name = args?.getOrNull(0) as? String ?: return@InvocationHandler null
                view.removeMessageListener(name)
                null
            }
            "setAudioMuted" -> null
            else -> common(proxy, m.name, args)
        }
    }

    private fun common(proxy: Any?, name: String, args: Array<out Any?>?): Any? = when (name) {
        "equals" -> proxy === args?.getOrNull(0)
        "hashCode" -> System.identityHashCode(proxy)
        "toString" -> "YomiWebViewGlue"
        else -> throw UnsupportedOperationException("WebView support library: $name")
    }
}

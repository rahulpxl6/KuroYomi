package app.cash.quickjs

import com.dokar.quickjs.alias.def
import java.io.Closeable
import java.util.concurrent.Executors
import kotlinx.coroutines.asCoroutineDispatcher
import kotlinx.coroutines.runBlocking

/**
 * The QuickJS API extensions are built against, on quickjs-kt, which bundles QuickJS for macOS, Linux and Windows.
 * Results come back as QuickJS gives them: String, Boolean, Integer for whole numbers, Double, Object[] for arrays, or null.
 */
class QuickJs private constructor() : Closeable {
    private val pool = Executors.newSingleThreadExecutor { Thread(it, "quickjs").apply { isDaemon = true } }
    private val dispatcher = pool.asCoroutineDispatcher()
    private val js = try {
        com.dokar.quickjs.QuickJs.create(dispatcher).apply {
            memoryLimit = 32L * 1024 * 1024
            maxStackSize = 512L * 1024
            evaluationTimeoutMillis = 5_000L
        }
    } catch (e: Throwable) {
        runCatching { dispatcher.close() }
        pool.shutdownNow()
        throw e
    }

    fun evaluate(script: String): Any? = evaluate(script, "?")

    fun evaluate(script: String, fileName: String): Any? = run { toJava(js.evaluate<Any?>(script, fileName, false)) }

    fun compile(sourceCode: String, fileName: String): ByteArray = run { js.compile(sourceCode, fileName, false) }

    fun execute(bytecode: ByteArray): Any? = run { toJava(js.evaluate<Any?>(bytecode)) }

    /** Exposes a Java object to scripts as a global. */
    fun <T : Any> set(name: String, type: Class<T>, obj: T) {
        js.def(name, type, obj)
    }

    override fun close() {
        try {
            js.close()
        } finally {
            try {
                dispatcher.close()
            } finally {
                pool.shutdownNow()
            }
        }
    }

    private fun <T> run(block: suspend () -> T): T =
        try {
            runBlocking { block() }
        } catch (e: com.dokar.quickjs.QuickJsException) {
            throw QuickJsException(e.message ?: "QuickJS error", e)
        }

    companion object {
        @JvmStatic fun create(): QuickJs = QuickJs()
    }
}

/** Arrays as Object[] and whole numbers as Integer, the way QuickJS hands them to Java. */
internal fun toJava(v: Any?, seen: MutableSet<Any> = java.util.Collections.newSetFromMap(java.util.IdentityHashMap())): Any? = when (v) {
    is List<*> -> {
        if (!seen.add(v)) null
        else try { Array(v.size) { toJava(v[it], seen) } } finally { seen.remove(v) }
    }
    is Map<*, *> -> {
        if (!seen.add(v)) null
        else try { v.entries.associate { (k, val0) -> k to toJava(val0, seen) } } finally { seen.remove(v) }
    }
    is Long -> if (v in Int.MIN_VALUE..Int.MAX_VALUE) v.toInt() else v
    is Double -> if (v == Math.rint(v) && Math.abs(v) <= Int.MAX_VALUE) v.toInt() else v
    else -> v
}

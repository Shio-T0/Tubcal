package tubcal.core

import android.util.Log
import androidx.annotation.Keep
import java.io.File
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject

/**
 * A module's Rust half: the desktop's own code, built for Android (native/). Words go
 * in and out as JSON. Each module's library has its own class of this, whose native
 * functions the library fills in as it's loaded.
 */
@Keep
abstract class Rust(private val name: String) {
    protected abstract fun open(context: android.content.Context, state: String, cache: String): String
    protected abstract fun call(what: String, body: String): String

    private val heard = MutableSharedFlow<JsonObject>(extraBufferCapacity = 512)

    /** What it says by itself. */
    val events: SharedFlow<JsonObject> = heard

    /** Its library is in memory and has its folders. Not on the main thread. */
    private val ready: String? by lazy {
        System.loadLibrary("phone_$name")
        open(Core.app, Core.folder(name).path, Core.cache(name).path).takeIf { it.isNotEmpty() }.also {
            if (it != null) Log.e("tubcal", "$name: $it")
            else {
                call("private", of("on" to Prefs.private).toString())
                synchronized(awake) { awake += this }
            }
        }
    }

    fun start() {
        ready?.let { throw Trouble(it) }
    }

    /** Asks it something and waits. Never on the main thread. */
    fun now(what: String, body: JsonElement = JsonNull): JsonElement {
        start()
        val a = parse(call(what, body.toString()))
        if (a.has("error")) throw Trouble(a.s("error"))
        return a.at("ok")
    }

    suspend fun ask(what: String, body: JsonElement = JsonNull): JsonElement = io { now(what, body) }
    suspend fun ask(what: String, vararg p: Pair<String, Any?>): JsonElement = ask(what, of(*p))

    /** From Rust, on any thread. */
    @Keep
    fun told(json: String) {
        (parse(json) as? JsonObject)?.let { heard.tryEmit(it) }
    }

    /** A secret Rust is about to write down, and one it has read again. */
    @Keep
    fun seal(secret: String): String? = Sealed.seal(secret)

    @Keep
    fun unseal(sealed: String): String? = Sealed.open(sealed)

    companion object {
        private val awake = mutableListOf<Rust>()

        /** Only in debug builds: `games|lichess at|{"at": "…"}` from adb, to point a room at a stand-in. */
        fun debug(words: String) = Core.scope.launch {
            val (room, what, body) = words.split('|', limit = 3)
            io { synchronized(awake) { awake.toList() }.filter { it.name == room }.forEach { Log.i("tubcal", "$room $what: ${it.now(what, parse(body))}") } }
        }

        /** A private session began or ended. */
        fun private(on: Boolean) {
            Core.scope.launch { io { synchronized(awake) { awake.toList() }.forEach { it.call("private", of("on" to on).toString()) } } }
        }
    }

    /** Listens from the moment this returns: nothing is said again for somebody who came late. */
    fun on(scope: CoroutineScope, does: suspend (JsonObject) -> Unit) = scope.launch(start = CoroutineStart.UNDISPATCHED) {
        heard.collect {
            try {
                does(it)
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                Log.e("tubcal", "$name: ${it.s("what")}", e)
            }
        }
    }
}

fun File.gone() = deleteRecursively()

package tubcal.core

import android.annotation.SuppressLint
import android.app.Application
import android.content.Context
import android.os.Handler
import android.os.Looper
import android.util.Log
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import java.io.File
import java.time.LocalDate
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineExceptionHandler
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** Something went wrong in a way to be told in these words. */
class Trouble(message: String) : Exception(message)

/** What everything has at hand. */
@SuppressLint("StaticFieldLeak")
object Core {
    lateinit var app: Application
        private set

    /** Lives as long as Tubcal does. What fails in it is told in a line, and nothing falls. */
    val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate + CoroutineExceptionHandler { _, e -> Say.failed(e) })
    private val main = Handler(Looper.getMainLooper())

    /** The window is on screen. */
    var shown by mutableStateOf(false)

    /** The minute it is, and the day, while the window is shown: for what pages work out from them only when they change. */
    var minute by mutableLongStateOf(Fmt.now() / 60)
        private set
    var today: LocalDate by mutableStateOf(LocalDate.now())
        private set

    fun init(a: Application) {
        app = a
        scope.launch {
            snapshotFlow { shown }.collectLatest {
                while (it) {
                    minute = Fmt.now() / 60
                    today = LocalDate.now()
                    delay(60_050 - System.currentTimeMillis() % 60_000)
                }
            }
        }
    }

    fun ui(does: () -> Unit) {
        if (Looper.myLooper() == Looper.getMainLooper()) does() else main.post(does)
    }

    /** Where a module keeps its things: its own folder, so taking it off can take them too. */
    fun folder(module: String): File = File(app.filesDir, "rooms/$module").apply { mkdirs() }
    fun cache(module: String): File = File(app.cacheDir, "rooms/$module").apply { mkdirs() }

    val debug: Boolean get() = tubcal.BuildConfig.DEBUG
}

suspend fun <T> io(does: suspend CoroutineScope.() -> T): T = withContext(Dispatchers.IO, does)

/** Where what the pages show is changed. Unlike `Core.ui`, it's done when this returns. */
suspend fun <T> main(does: suspend CoroutineScope.() -> T): T = withContext(Dispatchers.Main.immediate, does)

/** In words for people. */
fun Throwable.words(): String = when (this) {
    is Trouble -> message ?: "Something went wrong."
    is java.net.UnknownHostException, is java.net.ConnectException, is java.net.NoRouteToHostException -> "No connection right now."
    is java.net.SocketTimeoutException, is java.io.InterruptedIOException -> "It took too long to answer."
    is javax.net.ssl.SSLException -> "The connection wasn't secure, so it was closed."
    is java.io.IOException -> message?.takeIf { it.length < 120 && !it.contains("Exception") } ?: "The connection was lost."
    else -> "Something went wrong."
}

/** A line at the foot of the window, with perhaps something to do about it. */
object Say {
    class Line(val text: String, val bad: Boolean, val action: String, val does: (() -> Unit)?)

    var line by mutableStateOf<Line?>(null)
        private set
    private var going: Job? = null

    fun it(text: String) = put(Line(text, false, "", null))
    fun bad(text: String) = put(Line(text, true, "", null))
    fun offer(text: String, action: String, does: () -> Unit) = put(Line(text, false, action, does))
    fun failed(e: Throwable) {
        if (e is CancellationException) return
        Log.w("tubcal", "failed", e)
        bad(e.words())
    }

    fun gone() {
        line = null
    }

    private fun put(l: Line) = Core.ui {
        going?.cancel()
        line = l
        going = Core.scope.launch {
            delay(if (l.does != null) 7000 else 3200)
            line = null
        }
    }
}

/** What a page waits for: nothing yet, what came, or why it didn't. */
class Load<T>(private val scope: CoroutineScope, private val fetch: suspend (again: Boolean) -> T) {
    var value by mutableStateOf<T?>(null)
    var trouble by mutableStateOf<String?>(null)
        private set
    var busy by mutableStateOf(false)
        private set
    private var job: Job? = null

    init {
        ask(false)
    }

    /** Ask again, past what's kept. What's shown stays until the answer's here. */
    fun again() = ask(true)

    fun ask(again: Boolean) {
        job?.cancel()
        busy = true
        job = scope.launch {
            try {
                value = fetch(again)
                trouble = null
            } catch (e: CancellationException) {
                throw e
            } catch (e: Throwable) {
                Log.w("tubcal", "load", e)
                trouble = e.words()
            } finally {
                if (job === coroutineContext[Job]) busy = false
            }
        }
    }
}

/** A list that goes on: a slice at a time, the next when the end comes near. */
class Pages<T>(private val scope: CoroutineScope, private val key: (T) -> Any, private val fetch: suspend (after: Any?) -> Pair<List<T>, Any?>) {
    val items = mutableStateListOf<T>()
    var trouble by mutableStateOf<String?>(null)
        private set
    var busy by mutableStateOf(false)
        private set
    var ended by mutableStateOf(false)
        private set
    private var after: Any? = null
    private var job: Job? = null

    init {
        more()
    }

    fun more() {
        if (busy || ended) return
        busy = true
        job = scope.launch {
            try {
                val (new, next) = fetch(after)
                val had = items.mapTo(HashSet(), key)
                items += new.filter { had.add(key(it)) }
                after = next
                ended = next == null
                trouble = null
            } catch (e: CancellationException) {
                throw e
            } catch (e: Throwable) {
                Log.w("tubcal", "pages", e)
                trouble = e.words()
            } finally {
                busy = false
            }
        }
    }

    fun again() {
        job?.cancel()
        busy = false
        ended = false
        after = null
        items.clear()
        more()
    }
}

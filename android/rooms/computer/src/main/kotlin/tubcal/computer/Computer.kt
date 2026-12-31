// The computer this phone is linked to. It has no room: it keeps your things the same
// on both, and is the way to the Assistant, to an AniList sign-in and to Proton Mail
// Bridge there. The link itself is Rust (native/computer), the same crate the
// desktop's Phone module is built from.
package tubcal.computer

import android.net.ConnectivityManager
import android.net.Network
import android.util.Log
import androidx.annotation.Keep
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import tubcal.core.*

@Keep
object Lib : Rust("computer") {
    external override fun open(context: android.content.Context, state: String, cache: String): String
    external override fun call(what: String, body: String): String
}

object Set {
    private val c = Choices("computer")
    var step by c("step", true)
    var stepped by c("stepped", 0L)

    /** "Dismiss" on Today. */
    var later by c("later", false)

    fun forget() = c.forget()
}

/** The computer, as far as is known now. */
object Link {
    /** Null: not looked up yet. */
    var linked by mutableStateOf<Boolean?>(null)
        private set
    var name by mutableStateOf("")
        private set
    var since by mutableLongStateOf(0)
        private set

    /** Tubcal is open there and answers. */
    var here by mutableStateOf(false)
        private set
    var why by mutableStateOf("")
        private set

    /** What it said the last time: what it can do for this phone. */
    var facts by mutableStateOf(JsonObject(emptyMap()))
        private set

    /** Mail can get to Proton Mail Bridge there. */
    private var bridge = false

    suspend fun look() {
        val f = Lib.ask("facts").asObj
        main {
            linked = f.b("linked")
            name = f.s("name")
            since = f.i("since") ?: 0
        }
    }

    suspend fun hello() {
        val f = Lib.ask("hello").asObj
        main {
            facts = f
            name = f.s("name")
            val was = bridge
            bridge = f.b("bridge")
            if (bridge && !was) Modules.all.forEach { it.reached() }
        }
    }

    /** A code from the computer's screen, read or typed. */
    suspend fun knock(code: String) {
        main { Step.fresh() }
        Lib.ask("knock", "code" to code, "name" to phone())
        look()
        // the first time your things are brought together even if it was off for another computer
        main { Set.step = true }
        watch()
    }

    /** What this phone is called over there. */
    private fun phone(): String {
        val own = runCatching { android.provider.Settings.Global.getString(Core.app.contentResolver, android.provider.Settings.Global.DEVICE_NAME) }.getOrNull()
        return own?.takeIf { it.isNotBlank() } ?: android.os.Build.MODEL ?: "A phone"
    }

    suspend fun watch() {
        if (linked == true) Lib.ask("watch")
    }

    suspend fun unlink() {
        Lib.ask("unlink")
        main {
            here = false
            facts = JsonObject(emptyMap())
            Set.stepped = 0
        }
        look()
    }

    suspend fun heard(e: JsonObject) {
        when (e.s("what")) {
            "here" -> {
                val on = e.b("on")
                main {
                    here = on
                    if (!on) bridge = false
                    why = e.s("why")
                }
                if (on) {
                    hello()
                    Step.soon(0)
                }
            }
            "changed" -> Step.soon(600)
            // it lets this phone do something else now
            "facts" -> {
                val could = facts.b("step")
                hello()
                if (!could && facts.b("step")) Step.soon(0)
            }
            // it was unlinked over there
            "stranger" -> if (linked == true) {
                val was = name
                unlink()
                Say.bad("$was has unlinked this phone.")
            }
        }
    }
}

/** Brings the rooms here and there into step: who has something newer gives it to the other. */
object Step {
    var busy by mutableStateOf(false)
        private set
    var trouble by mutableStateOf<String?>(null)
        private set

    /** What came and went since the link was made, to say on the page: right after it there's more than one round. */
    var came by mutableStateOf(0)
        private set
    var went by mutableStateOf(0)
        private set
    private val one = Mutex()
    private var next: Job? = null

    /** The same in both, as far as the rooms are on both. */
    private val shares: List<Shared> get() = listOf<Shared>(Saved) + Modules.all.flatMap { it.shares }

    /** Another computer: from nothing. */
    fun fresh() {
        came = 0
        went = 0
    }

    fun soon(wait: Long) = Core.ui {
        next?.cancel()
        next = Core.scope.launch {
            delay(wait)
            // once it has begun it's let finish
            Core.scope.launch { run() }
        }
    }

    suspend fun run() {
        if (Link.linked != true || !Set.step || Prefs.private || !one.tryLock()) return
        try {
            main { busy = true }
            var (got, gave) = 0 to 0
            // a first time can take many rounds; more than this waits for the next
            for (i in 1..40) {
                val back = round()
                got += back.int("news")
                gave += back.int("sent")
                if (!back.b("more")) break
            }
            main {
                trouble = null
                came += got
                went += gave
                Set.stepped = Fmt.now()
            }
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            Log.i("tubcal", "in step: ${e.message}")
            main { trouble = e.words() }
        } finally {
            one.unlock()
            main { busy = false }
        }
    }

    private suspend fun round(): JsonObject = io {
        val all = shares
        val rooms = all.mapNotNull { s ->
            runCatching { of("kind" to s.kind, "all" to JsonObject(s.all())) }.onFailure { Log.w("tubcal", s.kind, it) }.getOrNull()
        }
        val back = Lib.now("step", of("rooms" to rooms, "kinds" to all.map { it.kind })).asObj
        for (c in back.list("came").objs()) {
            val s = all.find { it.kind == c.s("kind") } ?: continue
            val changes = c.obj("changes").mapValues { (_, v) -> if (v is JsonNull) null else v.asObj }
            // one that can't be taken is asked for again the next time
            runCatching {
                if (changes.isNotEmpty()) s.take(changes)
                Lib.now("took", of("kind" to s.kind, "all" to JsonObject(s.all())))
            }.onFailure { Log.w("tubcal", s.kind, it) }
        }
        back
    }
}

object Computer : Module {
    override val id = "computer"

    override suspend fun start() {
        Lib.on(Core.scope) { Link.heard(it) }
        Link.look()
        main { follow() }
    }

    private fun follow() {
        val net = Core.app.getSystemService(ConnectivityManager::class.java)
        val moved = object : ConnectivityManager.NetworkCallback() {
            override fun onAvailable(network: Network) {
                Core.scope.launch { runCatching { Lib.ask("moved") } }
            }
        }
        Core.scope.launch {
            snapshotFlow { Core.shown to (Link.linked == true) }.collectLatest { (shown, linked) ->
                if (!linked) return@collectLatest
                if (shown) {
                    runCatching { net.registerDefaultNetworkCallback(moved) }
                    Link.watch()
                    try {
                        while (true) {
                            delay(45_000)
                            if (!Link.here) continue
                            runCatching { Link.hello() }
                            Step.soon(0)
                        }
                    } finally {
                        runCatching { net.unregisterNetworkCallback(moved) }
                    }
                } else {
                    // what you did here goes over before Android puts Tubcal to sleep
                    if (Link.here) Step.run()
                    delay(4_000)
                    Lib.ask("rest")
                }
            }
        }
        Core.scope.launch { snapshotFlow { Saved.items }.drop(1).collectLatest { if (Link.here && !Step.busy) Step.soon(3_000) } }
        Core.scope.launch { snapshotFlow { Set.step to Prefs.private }.drop(1).collectLatest { (on, private) -> if (on && !private && Link.here) Step.soon(300) } }
    }

    override suspend fun check() {
        if (Link.linked == null) Link.look()
        if (Link.linked != true) return
        Step.run()
        Lib.ask("rest")
    }

    override suspend fun forget() {
        runCatching { Lib.ask("unlink") }
        Set.forget()
    }

    override fun full(entry: Entry) = true
    @Composable override fun Page(entry: Entry) = LinkPage(entry)
    @Composable override fun Settings() = Settled()

    override fun today(): Waiting? = if (Link.linked == false && !Set.later) Waiting(2) { Invite() } else null

    override val lends get() = Link.linked == true && Link.facts.list("lends").texts().contains("anilist")
    override suspend fun borrow(what: String): JsonObject? = Lib.ask("lend", "of" to what).asObj.takeIf { it.s("token").isNotEmpty() }

    override suspend fun doors(): JsonObject? = runCatching { Lib.ask("doors").asObj }.getOrNull()

    override val line: Line get() = Asking
}

/** The Assistant's way to the computer. */
private object Asking : Line {
    override val name get() = Link.name
    override val here get() = Link.here
    override val linked get() = Link.linked == true
    override val same get() = linked && Set.step
    override val state get() = Link.facts.obj("assistant")
    override val may get() = Link.facts.b("asks")
    override val events get() = Lib.events

    override suspend fun open(ask: JsonObject): Int = Lib.ask("assistant", ask).toString().toInt()
    override suspend fun say(line: Int, words: JsonObject) {
        Lib.ask("say", "line" to line, "v" to words)
    }

    override fun sound(line: Int, data: String) {
        Lib.now("sound", of("line" to line, "data" to data))
    }

    override suspend fun hang(line: Int) {
        Lib.ask("hang", "line" to line)
    }

    override suspend fun look() {
        runCatching { Link.hello() }
    }
}

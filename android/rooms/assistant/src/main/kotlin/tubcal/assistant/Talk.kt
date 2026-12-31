// One conversation with the Assistant on the computer, over one line. What it says is
// in far.rs (desktop/modules/assistant): the computer keeps the conversation, this
// only shows it, and does here what it's asked to (`Hands`).
package tubcal.assistant

import android.util.Base64
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.TimeoutCancellationException
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeout
import kotlinx.serialization.json.JsonObject
import tubcal.core.*
import tubcal.core.Line
import tubcal.ui.*

/** Something it looked at for an answer: a press opens it here. */
internal class Ref(val n: Int, val room: String, val title: String, val note: String)
internal class Said(val key: Int, val who: String, val words: String, val plain: String, val slips: List<Ref>)

/** What waits for a yes: a letter, a search of the web, or something for the computer's
 *  calendar (`was` where it was, `more` and `warn` what belongs to it, `yes` the button). */
internal class Waits(val kind: String, val room: String, val what: String, val to: String, val subject: String, val words: String, val was: String, val more: String, val warn: String, val yes: String)
internal class Past(val id: String, val title: String, val at: Long, val day: String)

internal object Talk {
    // ── the conversation ──
    var id by mutableStateOf("")
        private set
    var title by mutableStateOf("")
        private set
    val lines = mutableStateListOf<Said>()
    var tries by mutableStateOf<List<String>>(emptyList())
        private set

    /** Asked here and not yet said back by the computer. */
    var asked by mutableStateOf("")
        private set
    var live by mutableStateOf("")
        private set
    var doing by mutableStateOf("")
        private set
    var busy by mutableStateOf(false)
        private set
    var trouble by mutableStateOf("")
    var waits by mutableStateOf<Waits?>(null)
        private set
    var sending by mutableStateOf(false)
        private set

    /** How often something was asked here: the page goes to its end then. */
    var turns by mutableIntStateOf(0)
        private set
    val empty get() = lines.isEmpty() && asked.isEmpty() && live.isEmpty()

    /** Null: not asked for yet. */
    var past by mutableStateOf<List<Past>?>(null)
        private set
    var pastOf by mutableStateOf("")
        private set

    // ── aloud ──
    var aloud by mutableStateOf(false)
        private set
    private var said by mutableStateOf(Mode.Off)
    var heard by mutableStateOf("")
        private set

    /** Something written makes it think too, with the microphone closed. */
    val mode get() = if (!aloud && busy && said != Mode.Speaking) Mode.Thinking else said

    /** It has begun to listen, so "off" is the end of it. */
    private var begun = false

    /** What played when the talk began: it goes on after it. */
    private var quiet: List<Module> = emptyList()

    /** It opened something here, so the page isn't on the screen any more: the strip goes on for a while. */
    var recent by mutableStateOf(false)
        private set

    // ── the line ──
    val way: Line? get() = Modules.all.firstNotNullOfOrNull { it.line }

    @Volatile
    private var line: Int? = null

    @Volatile
    private var opening = false
    var open by mutableStateOf(false)
        private set
    private val out = Channel<JsonObject>(Channel.UNLIMITED)

    /** A question that went over a line, until the computer says it back: the line can
     *  have been dead already. */
    private class Sent(val line: Int, val ask: JsonObject)

    @Volatile
    private var sent: Sent? = null
    private var count = 0

    fun start() {
        val w = way ?: return
        Aloud.taken = { if (aloud) end() else tell("stop" to true) }
        Aloud.report = { out.trySend(it) }
        Core.scope.launch(Dispatchers.Default) { w.events.collect { e -> runCatching { came(e) }.onFailure { if (it is CancellationException) throw it else android.util.Log.w("tubcal", "assistant", it) } } }
        Core.scope.launch(Dispatchers.Default) {
            for (m in out) {
                // what was played is only worth telling at once
                if (line == null && !m.has("played")) open(id)
                val l = line
                if (l != null && m.has("ask") && !m.has("reply")) sent = Sent(l, m)
                if (l != null) runCatching { w.say(l, m) }.onFailure { main { trouble = it.words() } }
                else if (!m.has("played")) main {
                    busy = false
                    if (!m.has("end") && !m.has("stop") && trouble.isEmpty()) trouble = "${w.name.ifEmpty { "The computer" }} can't be reached right now."
                }
            }
        }
        Core.scope.launch {
            snapshotFlow { Core.shown }.collectLatest { shown ->
                if (shown) return@collectLatest
                if (aloud) end()
                // an answer that's coming is finished on the computer, and is there when you're back
                delay(3_000)
                hang()
            }
        }
        // a private session is a conversation of its own, and nobody writes it down
        Core.scope.launch {
            snapshotFlow { Prefs.private }.drop(1).collectLatest {
                if (aloud) end()
                hang()
                empty("")
                if (Nav.top.page in Assistant.pages) open("")
            }
        }
        Core.scope.launch {
            snapshotFlow { (busy || aloud) to (Nav.top.page in Assistant.pages) }.distinctUntilChanged().collectLatest { (going, shown) ->
                if (shown) recent = false
                else if (recent && !going) {
                    delay(9_000)
                    recent = false
                }
            }
        }
        Core.scope.launch { snapshotFlow { aloud }.collectLatest { Window.stayAwake(it) } }
    }

    private fun there(): JsonObject {
        val p = Modules.all.firstNotNullOfOrNull { m -> m.playing?.let { m to it } }
        return of("room" to Nav.room, "playing" to p?.let { (m, p) -> of("title" to p.title, "from" to p.from, "at" to p.at, "long" to p.long, "paused" to (p.paused && m !in quiet)) })
    }

    /** One line at a time. `want`: the conversation to go on with. */
    suspend fun open(want: String = id) {
        val w = way ?: return
        if (line != null || opening || !w.linked || !w.here || !w.may || w.state.isEmpty()) return
        opening = true
        try {
            val ask = main { of("id" to want, "private" to Prefs.private, "there" to there()) }
            line = w.open(ask)
            Aloud.begin()
            main { open = true }
        } catch (e: Trouble) {
            sent = null
            main {
                trouble = e.words()
                busy = false
            }
        } finally {
            opening = false
        }
    }

    private suspend fun hang() {
        val l = line ?: return
        line = null
        Aloud.hush()
        main {
            open = false
            still()
        }
        runCatching { way?.hang(l) }
    }

    /** Nothing goes on any more. */
    private fun still() {
        busy = false
        doing = ""
        heard = ""
        sending = false
        waits = null
        said = Mode.Off
        Aloud.speaking = false
        Aloud.mine = true
        if (aloud) {
            aloud = false
            Aloud.deaf()
        }
        loud()
    }

    private fun empty(id: String) {
        this.id = id
        title = ""
        lines.clear()
        asked = ""
        live = ""
        trouble = ""
    }

    // ── what's said here ──
    fun tell(vararg p: Pair<String, Any?>) {
        out.trySend(of(*p, "there" to there()))
    }

    fun ask(words: String, aloud: Boolean = Set.aloud) {
        val w = words.trim()
        if (w.isEmpty()) return
        turns++
        // a yes or a no to what waits isn't a line of its own
        if (waits == null) {
            asked = w
            busy = true
        }
        live = ""
        trouble = ""
        tell("ask" to w, "aloud" to aloud, "reply" to if (waits != null) true else null)
    }

    /** What couldn't be asked. */
    fun again() = ask(asked)

    fun fresh() {
        empty("")
        tell("fresh" to true)
    }

    fun go(p: Past) {
        if (p.id == id) return
        empty(p.id)
        title = p.title
        tell("open" to p.id)
    }

    fun drop(p: Past) {
        past = past?.filter { it.id != p.id }
        tell("delete" to p.id)
    }

    fun clear() {
        past = emptyList()
        empty("")
        tell("clear" to true)
    }

    fun look(words: String) = tell("past" to words)

    fun yes() {
        sending = true
        tell("yes" to true)
    }

    fun no() = tell("no" to true)
    fun change() = tell("change" to true)
    fun stop() = tell("stop" to true)

    /** The ring. */
    fun press() {
        when {
            mode == Mode.Speaking || mode == Mode.Thinking -> stop()
            aloud -> end()
            else -> talk()
        }
    }

    fun talk() {
        if (way?.state?.b("hears") != true) {
            trouble = "Voice isn't installed on the computer. Add it there in Settings → Assistant."
            return
        }
        Window.with(Aloud.MIC, "The Assistant needs the microphone to hear you.") { begin() }
    }

    private fun begin() {
        if (aloud) return
        hushed()
        val w = way ?: return
        if (!Aloud.listen { data -> line?.let { l -> runCatching { w.sound(l, data) } } }) {
            loud()
            trouble = "The microphone isn't available. Another app may be using it."
            return
        }
        trouble = ""
        begun = false
        aloud = true
        said = Mode.Listening
        tell("talk" to true, "over" to (Aloud.over && Set.over))
    }

    fun end() {
        if (!aloud) return
        aloud = false
        Aloud.deaf()
        Aloud.hush()
        said = Mode.Off
        heard = ""
        tell("end" to true)
        loud()
    }

    /** One thing at a time: what plays waits. */
    private fun hushed() {
        if (quiet.isEmpty()) quiet = Modules.all.filter { it.playing?.paused == false }
        Modules.sounds("assistant")
    }

    private fun loud() {
        val all = quiet
        quiet = emptyList()
        Core.scope.launch { all.forEach { runCatching { it.control("resume", null) } } }
    }

    /** True: it was only quiet for the talk, and stays so. */
    suspend fun keepQuiet(m: Module): Boolean = main { (m in quiet).also { quiet = quiet - m } }

    /** Something else of Tubcal's starts to sound. */
    fun quietFor(who: String) {
        if (who == "assistant") return
        quiet = emptyList()
        if (aloud) end()
        else if (said == Mode.Speaking) {
            Aloud.hush()
            stop()
        }
    }

    suspend fun left() = main { if (Nav.top.page !in Assistant.pages) recent = true }
    fun strip(on: Boolean) {
        if (on) Nav.go("assistant").also { while (Nav.top.page !in Assistant.pages && Nav.back()) Unit } else {
            recent = false
            if (aloud) end()
        }
    }

    // ── what the computer says ──
    private suspend fun came(e: JsonObject) {
        if (e.s("what") !in setOf("answer", "sound", "over")) return
        // the first answer can be faster than the number of its line
        while (opening) delay(5)
        if (e.int("line") != line) return
        when (e.s("what")) {
            "sound" -> Aloud.sound(Base64.decode(e.s("data"), Base64.DEFAULT))
            "over" -> {
                line = null
                Aloud.hush()
                main {
                    val was = busy || aloud
                    open = false
                    still()
                    // not heard yet: it's asked again with the new line
                    if (sent != null) busy = true
                    else if (was || e.s("error").isNotEmpty()) trouble = e.s("error").ifEmpty { "Lost the connection to the computer. Any answer in progress is finished there." }
                }
                delay(1_500)
                // with the answer that was finished in the meantime
                if (sent != null || main { Core.shown && Nav.top.page in Assistant.pages }) open(id)
            }
            else -> {
                val v = e.obj("v")
                if (v.has("say")) {
                    Aloud.say(v.i("say")!!, v.int("rate"), v.int("samples"))
                    main { if (!aloud) hushed() }
                } else if (v.b("hush")) Aloud.hush()
                else main { answered(v) }
            }
        }
    }

    private fun line(v: JsonObject) = Said(count++, v.s("who"), v.s("words"), v.s("plain"), v.list("slips").objs().map { Ref(it.int("n"), it.s("room"), it.s("title"), it.s("note")) })

    private fun answered(v: JsonObject) {
        v.obj("talk").takeIf { it.isNotEmpty() }?.let { t ->
            val waiting = asked
            empty(t.s("id"))
            title = t.s("title")
            lines += t.list("lines").objs().map(::line)
            tries = t.list("tries").texts()
            // asked before the line was there: it's on its way
            if (busy) asked = waiting
            // it went over a line that was gone already: asked again, once
            sent?.takeIf { it.line != line }?.let { lost ->
                sent = null
                val words = lost.ask.s("ask")
                if (lines.lastOrNull { it.who == "you" }?.words != words) {
                    asked = words
                    busy = true
                    out.trySend(lost.ask)
                }
            }
        }
        if (v.has("title")) {
            title = v.s("title")
            id = v.s("id")
        }
        v.obj("add").takeIf { it.isNotEmpty() }?.let {
            if (it.s("who") == "you") {
                asked = ""
                sent = null
            } else live = ""
            lines += line(it)
        }
        if (v.has("live")) live = v.s("live")
        if (v.b("unlive")) live = ""
        if (v.has("doing")) doing = v.s("doing")
        if (v.has("busy")) {
            busy = v.b("busy")
            if (!busy) {
                asked = ""
                doing = ""
            }
        }
        if (v.has("heard")) heard = v.s("heard")
        if (v.b("sending")) sending = true
        // null: nothing waits any more
        if ("waiting" in v) {
            sending = false
            val w = v.obj("waiting")
            waits = if (w.isEmpty()) null else Waits(w.s("kind"), w.s("room"), w.s("what"), w.s("to"), w.s("subject"), w.s("words"), w.s("was"), w.s("more"), w.s("warn"), w.s("yes"))
        }
        if (v.has("mode")) mode(v.s("mode"))
        if (v.has("past")) {
            past = v.list("past").objs().map { Past(it.s("id"), it.s("title"), it.i("at") ?: 0, it.s("day")) }
            pastOf = v.s("words")
        }
        if (v.has("trouble")) {
            trouble = v.s("trouble")
            if (trouble.isNotEmpty()) {
                asked = ""
                // it couldn't begin
                if (aloud && !begun) end()
            }
        } else if (v.has("n")) does(v)
    }

    private fun mode(m: String) {
        said = when (m) {
            "listening" -> Mode.Listening
            "hearing" -> Mode.Hearing
            "thinking" -> Mode.Thinking
            "speaking" -> Mode.Speaking
            else -> Mode.Off
        }
        Aloud.mine = said != Mode.Speaking
        Aloud.speaking = said == Mode.Speaking
        if (said != Mode.Hearing) heard = ""
        if (said != Mode.Off) begun = true
        else if (aloud && begun) end()
        else if (!aloud) loud()
    }

    private fun does(a: JsonObject) {
        Core.scope.launch {
            val (ok, words) = try {
                true to withTimeout(23_000) { Hands.does(a) }
            } catch (e: TimeoutCancellationException) {
                false to "It took too long on the phone."
            } catch (e: Trouble) {
                false to e.words()
            }
            tell("did" to a.i("n"), "ok" to ok, "words" to words)
        }
    }
}

package tubcal.chat

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import tubcal.core.*

@Serializable
data class May(val name: Boolean = false, val invite: Boolean = false, val remove: Boolean = false, val encrypt: Boolean = false)

/** What stands over a conversation, and what's to know before you write. */
@Serializable
data class Head(
    val key: String, val account: String = "", val id: String = "", val name: String = "", val face: String = "", val crest: String = "", val other: String? = null, val direct: Boolean = false,
    val encrypted: Boolean = false, val public: Boolean = false, val space: Boolean = false, val under: String = "", val line: String = "", val column: Boolean = false, val asked: String = "", val topic: String = "",
    val alias: String? = null, val moved: String? = null, val closed: String = "", val closed_act: String = "", val warning: String = "", val warning_act: String = "", val held: Boolean = false,
    val sure: String = "", val ring: String = "all", val pinned: Boolean = false, val new: Boolean = false, val lock: String = "", val lock_note: String = "", val joined: Int = 0,
    val hint: String = "", val may: May = May(), val typing: String = "", val call: String = "",
)

@Serializable
data class Answered(val who: String = "", val words: String = "", val event: String = "")

@Serializable
data class Mark(val sign: String, val key: String, val count: Int = 0, val mine: Boolean = false, val who: String = "")

@Serializable
data class Reader(val name: String = "", val id: String = "", val face: String = "")

@Serializable
data class Choice(val id: String, val text: String = "", val votes: Int = 0, val share: Float = 0f, val mine: Boolean = false)

@Serializable
data class Body(
    val kind: String = "", val paras: List<JsonObject> = emptyList(), val emote: Boolean = false, val faint: Boolean = false, val big: Boolean = false,
    val url: String = "", val full: String = "", val w: Int = 0, val h: Int = 0, val sticker: Boolean = false, val name: String = "", val caption: List<JsonObject> = emptyList(),
    val note: String = "", val secs: Double = 0.0, val wave: List<Float> = emptyList(), val length: String = "", val mime: String = "",
    val over: Boolean = false, val many: Boolean = false, val answers: List<Choice> = emptyList(), val busy: Boolean = false,
)

/** A line of a conversation: something said, or a day, a note, the place where what's new begins. */
@Serializable
data class Said(
    val key: String, val kind: String = "said", val words: String = "", val more: Int = 0, val lit: Boolean = false,
    val who: String = "", val user: String = "", val face: String = "", val mine: Boolean = false, val event: String? = null, val at: Long = 0, val first: Boolean = false, val last: Boolean = false,
    val waits: Boolean = false, val time: String = "", val `when`: String = "", val edited: Boolean = false, val can_edit: Boolean = false, val can_reply: Boolean = false, val can_remove: Boolean = false,
    val loud: Boolean = false, val state: Int = 0, val progress: Float? = null, val stuck: String = "", val shield: String? = null, val red: Boolean = false, val reply: Answered? = null,
    val marks: List<Mark> = emptyList(), val letter: JsonObject? = null, val readers: List<Reader> = emptyList(), val readers_text: String = "", val body: Body = Body(),
) {
    /** It carries a file of its own. */
    val file get() = body.kind in setOf("picture", "video", "voice", "sound", "file")
    val pictured get() = body.kind == "picture" || body.kind == "video"
}

/** A file that goes with the next message. */
class Added(val path: String, val name: String, val note: String, val warn: String, val picture: Boolean, val secs: Double = 0.0, val w: Int = 0, val h: Int = 0, val still: String = "")

/** The conversation that's open. It stays with its page, though the page is out of sight. */
class Talking(val key: String, private val scope: CoroutineScope) : AutoCloseable {
    val account = key.substringBefore('|')
    var head by mutableStateOf<Head?>(null)
        private set
    var lines by mutableStateOf<List<Said>?>(null)
        private set

    /** "wait" while the account comes up, "open", "asked" for an invitation. */
    var state by mutableStateOf("")
        private set
    var trouble by mutableStateOf("")
        private set
    var more by mutableStateOf(false)
        private set
    var loading by mutableStateOf(false)
        private set
    var typing by mutableStateOf("")
        private set

    // ── what you're writing ──
    var text by mutableStateOf(TextFieldValue(""))
    var reply by mutableStateOf<Answered?>(null)

    /** The line whose words you're changing. */
    var editing by mutableStateOf<String?>(null)
        private set
    val files = mutableStateListOf<Added>()
    var adding by mutableStateOf(false)
        private set
    var sending by mutableStateOf(false)
        private set
    private var before = ""
    private val named = LinkedHashMap<String, String>()
    var people by mutableStateOf<Pair<Int, List<Human>>?>(null)
        private set

    private val news = Channel<Unit>(Channel.CONFLATED)
    private var drafted = false
    private var asks: Job? = null

    init {
        Voice.after = { l -> lines.orEmpty().let { all -> all.getOrNull(all.indexOfFirst { it.key == l.key } + 1) }?.takeIf { it.body.kind == "voice" && it.mine == l.mine } }
        scope.launch {
            for (x in news) {
                read()
                // several changes in a row are one
                delay(24)
            }
        }
        Lib.on(scope) { e ->
            when (e.s("what")) {
                "lines" -> news.trySend(Unit)
                "head" -> top()
                "typing" -> typing = e.s("words")
                // the account came up, or the room was joined
                "list", "accounts" -> if (state != "open") open() else top()
            }
        }
    }

    /** Opens it, or finds it still open. */
    fun open() {
        if (asks?.isActive == true) return
        asks = scope.launch {
            top()
            try {
                state = Lib.ask("open", "key" to key).s("state")
                trouble = ""
            } catch (e: Trouble) {
                trouble = e.message ?: ""
                return@launch
            }
            if (state != "open") return@launch
            news.trySend(Unit)
            if (!drafted) {
                drafted = true
                val d = Lib.ask("draft", "key" to key)
                if (d !is JsonNull && text.text.isEmpty()) {
                    text = TextFieldValue(d.s("text"), TextRange(d.s("text").length))
                    reply = d.obj("reply").takeIf { it.has("event") }?.to()
                }
            }
        }
    }

    private suspend fun top() {
        val h = Lib.ask("head", "key" to key)
        if (h.b("gone")) {
            head = null
            if (state == "open") trouble = "You're no longer in this conversation."
        } else head = h.to<Head>().also { typing = it.typing }
    }

    private suspend fun read() {
        val was = lines.orEmpty().associateBy { it.key }
        val v = Lib.ask("lines", "shown" to 0)
        // another conversation is the open one now
        if (v.s("key") != key) return
        val l = io { v.list("lines").to<List<Said>>().map { n -> was[n.key]?.takeIf { it == n } ?: n } }
        more = v.b("more")
        loading = v.b("loading")
        lines = l
    }

    fun earlier() {
        if (more && !loading) scope.launch { runCatching { Lib.ask("earlier") } }
    }

    /** You've seen what's there. */
    fun seen() = scope.launch { Lib.ask("read") }

    // ── writing ──

    private var keeps: Job? = null
    private var names: Job? = null

    fun write(v: TextFieldValue) {
        val changed = v.text != text.text
        text = v
        if (changed) {
            keep()
            if (Set.typing && editing == null) scope.launch { Lib.ask("writing", "on" to v.text.isNotBlank()) }
        }
        names?.cancel()
        names = scope.launch {
            val at = v.selection.start
            if (!v.selection.collapsed || '@' !in v.text.take(at)) {
                people = null
                return@launch
            }
            val r = Lib.ask("names", "text" to v.text, "at" to at)
            people = if (r is JsonNull) null else r.int("from") to r.list("all").to()
        }
    }

    /** What you've written stays, encrypted, until you send it. */
    private fun keep(now: Boolean = false) {
        if (editing != null || !drafted) return
        keeps?.cancel()
        keeps = (if (now) Core.scope else scope).launch {
            if (!now) delay(600)
            Lib.ask("keep", "key" to key, "text" to text.text, "reply" to reply?.event)
        }
    }

    fun name(p: Human) {
        val (from, _) = people ?: return
        val at = text.selection.start.coerceAtLeast(from)
        val put = "@${p.name} "
        named["@${p.name}"] = p.id
        people = null
        text = TextFieldValue(text.text.replaceRange(from, at, put), TextRange(from + put.length))
        keep()
    }

    fun answer(l: Said) {
        scope.launch {
            val w = Lib.ask("words", "line" to l.key)
            if (editing != null) stop()
            reply = Answered(w.s("who"), w.s("short"), l.event ?: return@launch)
            keep()
        }
    }

    fun change(l: Said) {
        scope.launch {
            val w = Lib.ask("words", "line" to l.key).s("text")
            if (editing == null) before = text.text
            editing = l.key
            reply = null
            text = TextFieldValue(w, TextRange(w.length))
        }
    }

    /** Leaves the answer, or the message you were changing, as it was. */
    fun stop() {
        if (editing != null) {
            editing = null
            text = TextFieldValue(before, TextRange(before.length))
        }
        reply = null
        keep()
    }

    val ready get() = !sending && !adding && (text.text.isNotBlank() || files.isNotEmpty() && editing == null)

    fun send(then: () -> Unit) {
        if (!ready) return
        sending = true
        val words = text.text.trim()
        val with = named.filterKeys { it in words }.map { (n, id) -> listOf(n, id) }
        val line = editing
        val gone = files.toList()
        scope.launch {
            try {
                if (line != null) {
                    Lib.ask("edit", "line" to line, "text" to words, "names" to with)
                    editing = null
                    text = TextFieldValue(before, TextRange(before.length))
                } else {
                    Lib.ask(
                        "send", "text" to words, "names" to with, "reply" to reply?.event,
                        "files" to gone.map { mapOf("path" to it.path, "name" to it.name, "secs" to it.secs, "w" to it.w, "h" to it.h, "still" to it.still) },
                    )
                    // what you wrote meanwhile stays
                    if (text.text.trim() == words) text = TextFieldValue("")
                    reply = null
                    files.removeAll(gone)
                    keeps?.cancel()
                    keep()
                    then()
                }
            } finally {
                sending = false
            }
        }
    }

    /** Files from the picker, the camera or another app. */
    fun add(does: suspend () -> List<Added>) {
        if (adding) return
        adding = true
        scope.launch {
            try {
                files += does()
            } finally {
                adding = false
            }
        }
    }

    fun put(given: String) {
        val t = listOf(text.text, given).filter { it.isNotBlank() }.joinToString("\n")
        text = TextFieldValue(t, TextRange(t.length))
        keep()
    }

    override fun close() {
        keep(true)
        Voice.left(key)
        Core.scope.launch {
            if (Set.typing) Lib.ask("writing", "on" to false)
            Lib.ask("close", "key" to key)
        }
    }

    companion object {
        /** The message to go to in the conversation that's being opened. */
        var seek by mutableStateOf("")
    }
}

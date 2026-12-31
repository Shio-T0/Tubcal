// What a module plugs into. Each is a split APK of its own, on the phone only when
// it was asked for. The window, Today, Saved and Settings only ever talk to modules
// through here, so nothing in the core names a room's code.
package tubcal.core

import android.content.Intent
import androidx.compose.runtime.Composable
import kotlinx.serialization.json.JsonObject

/** Where in something you stopped, to go on from. */
class Resume(
    val module: String,
    /** "Episode 7 of 12", "Chapter 3". */
    val kicker: String,
    val title: String,
    val note: String,
    val picture: String?,
    /** 0 to 1. */
    val progress: Float,
    val at: Long,
    /** The picture is upright: a cover. */
    val tall: Boolean = false,
    /** "Play", "Read on". */
    val verb: String = "Play",
    val referer: String? = null,
    val open: () -> Unit,
)

/** A room's part of the Today page. */
class Waiting(
    /** Lower comes first: 0 somebody waits for you, 1 new today, 2 it's there. */
    val rank: Int,
    val content: @Composable () -> Unit,
)

/** Something found by its name, in any room. */
class Found(
    val title: String,
    val note: String,
    val picture: String? = null,
    val tall: Boolean = false,
    val round: Boolean = false,
    val icon: Int? = null,
    /** How well it fits; the best room's results come first. */
    val sure: Float = 1f,
    val open: () -> Unit,
)

/** What plays, for the strip over the bar and for the Assistant. */
class Playing(val title: String, val from: String, val at: Double, val long: Double, val paused: Boolean)

/** Mail, as the Calendar needs it: letters to an event's guests. */
interface Letters {
    /** What it can write from: a state, so that whoever reads it hears of a new account. */
    val addresses: List<String>

    /** `from`, `to` ([{name, mail}]), `subject`, `words`, and the event itself in `ics`, sent as `method`. */
    suspend fun send(letter: JsonObject)
}

/** The Calendar, as Mail needs it: an invitation that came, by its text. `me`: whose mail it was. */
interface Dates {
    /** Goes up when something in it has changed. */
    val turn: Int

    /** What it is, when, and whether it's on the calendar already. Null: nothing it understands. */
    suspend fun look(ics: String, me: List<String>, from: String): JsonObject?

    /** Puts it on the calendar and answers whoever asked: "yes", "maybe", "no", or "" to only put it there. */
    suspend fun put(ics: String, me: List<String>, say: String)
    fun open(ics: String)
}

interface Module {
    val id: String

    /** The first words of its routes: `title` for `title:21`. */
    val pages: Set<String> get() = setOf(id)

    // ── life ──
    /** As Tubcal starts, on the main thread: nothing slow. */
    fun init() {}

    /** Off the main thread, once the window is up. */
    suspend fun start() {}

    /** Now and then while Tubcal is closed: what's new, for a notice. */
    suspend fun check() {}

    /** A button in one of its notices (`Notices.does`): what, about which, and the words written there. */
    suspend fun noticed(what: String, arg: String, words: String) {}

    /** About to be taken off with everything it kept. Its folders go by themselves. */
    suspend fun forget() {}

    /** How to get a picture whose address only this room knows (a message's, opened in memory). */
    fun pictures(to: coil3.ComponentRegistry.Builder) {}

    // ── the window ──
    @Composable fun Page(entry: Entry) {}

    /** The page takes the whole screen: no bar under it. */
    fun full(entry: Entry): Boolean = false

    /** The bar's mark: "3". Read as it's drawn. */
    val note: String get() = ""
    fun today(): Waiting? = null
    fun resumes(): List<Resume> = emptyList()
    @Composable fun Settings() {}

    /** Over the bar while something plays. */
    val strip: Boolean get() = false
    @Composable fun Strip() {}

    /** Over the whole window. */
    val over: Boolean get() = false

    /** And hides it all: a press of Back is its own. */
    val covers: Boolean get() = over

    /** Out of the way: a notice or another app opens a page that has to be seen. */
    fun uncover() {}
    @Composable fun Over() {}

    // ── what happens elsewhere ──
    suspend fun find(words: String): List<Found> = emptyList()

    /** Open a saved thing of its own. False: it isn't. */
    fun openSaved(item: JsonObject): Boolean = false

    /** An address it can show itself, met in any room. */
    fun address(url: String): Boolean = false

    /** A link from another app. */
    fun link(intent: Intent): Boolean = false

    /** `who` starts to sound: one thing at a time. */
    fun hush(who: String) {}
    val playing: Playing? get() = null

    /** What one room does for another: only Mail has the first, only the Calendar the second. */
    val letters: Letters? get() = null
    val dates: Dates? get() = null

    // ── asked for by the Assistant, from the computer (rooms/assistant) ──
    /** One of its pages by its name on the computer, with the words to look for there. False: it has no such page. */
    fun shows(page: String, words: String): Boolean = false

    /**
     * Plays a thing of its own, or this episode of it (0: the newest; none: where they are),
     * and says what plays, in a sentence. Null: it isn't its own, or isn't something to play.
     */
    suspend fun play(item: JsonObject, episode: Int?): String? = null

    /** Something done to what plays ("pause", "jump_to" with seconds), and what became of it. Null: it can't do that. */
    suspend fun control(what: String, to: Double?): String? = null

    /** A letter, ready on the screen to go on with: `{to, subject, words, answers}`. */
    suspend fun compose(letter: JsonObject): Boolean = false

    /** What it keeps in step with the computer. */
    val shares: List<Shared> get() = emptyList()

    /** A sign-in the computer already has, for a room here that wants one: the Computer module asks for it. */
    val lends: Boolean get() = false
    suspend fun borrow(what: String): JsonObject? = null

    /** Proton Mail Bridge's ports on the computer, as ports of this phone's: `{"1143": 41233}`. Null: there's no computer. */
    suspend fun doors(): JsonObject? = null

    /** Another module's `doors` lead somewhere again: the computer is there and lets this phone through. */
    fun reached() {}

    /** The way to the Assistant on the computer. */
    val line: Line? get() = null

    /** It can bring a film from other people's computers. */
    val peers: Peers? get() = null
}

/** The computer's Assistant, as the Assistant here meets it: lines with a number each. */
interface Line {
    /** The computer's name. */
    val name: String
    val linked: Boolean

    /** What's yours is kept the same on both. */
    val same: Boolean

    /** Tubcal is open there and answers. */
    val here: Boolean

    /** What the Assistant said of itself: `{ready, trouble, mind, hears, speaks}`, empty when it isn't there. */
    val state: JsonObject

    /** The computer lets this phone ask. */
    val may: Boolean

    /** `{what: "answer", line, v}`, `{what: "sound", line, data}`, `{what: "over", line, error}`. */
    val events: kotlinx.coroutines.flow.SharedFlow<JsonObject>

    suspend fun open(ask: JsonObject): Int
    suspend fun say(line: Int, words: JsonObject)

    /** 16 bit, one channel, in base64. Not on the main thread. */
    fun sound(line: Int, data: String)
    suspend fun hang(line: Int)

    /** Asks the computer anew what it can do. */
    suspend fun look()
}

/** The P2P module, as Films meets it. */
interface Peers {
    /** An address on this phone where the film plays while it arrives, and its subtitles as files. */
    suspend fun open(source: JsonObject): Pair<String, List<JsonObject>>
    fun close()
}

/**
 * Some of what a module keeps, as records that can go to the computer and come from
 * it: each has a name of its own and is whole. What changed and when is worked out
 * by comparing (rooms/computer), so a store only has to say what it has and take
 * what it's given.
 */
interface Shared {
    /** The same as the desktop's: "news.feeds". */
    val kind: String
    suspend fun all(): Map<String, JsonObject>

    /** Null: it's gone on the other side. */
    suspend fun take(changes: Map<String, JsonObject?>)
}

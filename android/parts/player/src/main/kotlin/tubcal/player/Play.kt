package tubcal.player

import androidx.compose.runtime.Composable
import kotlinx.serialization.json.JsonObject

/**
 * Subtitles. `from`: whose they are, when there's more than one place they can come
 * from. `fetch` brings them when they're chosen, as a file's address: `url` only
 * tells them apart then.
 */
class Words(val url: String, val label: String, val lang: String, val mime: String, val from: String = "", val fetch: (suspend () -> String)? = null) {
    /** Where they are now. */
    internal var at = if (fetch == null) url else ""

    /** Their place in the video itself. */
    internal var inside: androidx.media3.common.TrackGroup? = null
}

/** One size it comes in, when each has an address of its own. */
class Rung(val label: String, val height: Int, val url: String)

/** A part of it with a name: a chapter. */
class Mark(val at: Double, val title: String)

/** Something most people skip. */
class Skip(val from: Double, val to: Double, val words: String)

/** Small pictures of it on sheets, for finding a place: `across` by `down` on each. */
class Frames(val sheets: List<String>, val across: Int, val down: Int, val width: Int, val height: Int, val count: Int, val each: Double)

/** Where it comes from, as it is right now. */
class Stream(
    /** HLS, DASH or a plain file; or `manifest`, a DASH manifest itself. */
    val url: String = "",
    val manifest: String = "",
    val mime: String? = null,
    val rungs: List<Rung> = emptyList(),
    val words: List<Words> = emptyList(),
    val headers: Map<String, String> = emptyMap(),
    val live: Boolean = false,
    val marks: List<Mark> = emptyList(),
    val skips: List<Skip> = emptyList(),
    val frames: Frames? = null,
)

/**
 * Something to play. A room makes these: it says what it is, where it comes from,
 * what follows it, and what's shown under the picture.
 */
abstract class Play {
    /** As the computer calls it: `yt:<id>`, `anime:<id>:<n>`. */
    abstract val id: String
    abstract val module: String
    abstract val title: String
    abstract val by: String
    open val picture: String? get() = null

    /** What's kept with your place in it, and in Saved. */
    abstract val item: JsonObject

    /** Where else it can be seen when it doesn't play here: what the button says, and the address. */
    open val elsewhere: Pair<String, String>? get() = null

    /** Only something to hear: the room draws the whole page itself. */
    open val sound: Boolean get() = false

    /** Places in it are kept, and it goes on from there. */
    open val kept: Boolean get() = true

    /** Where to begin, when the room keeps the places itself. */
    open suspend fun from(): Double? = null

    /** Its own speed; null is yours. */
    open val speed: Float? get() = null

    /** Silences in it go by faster. */
    open val quiet: Boolean get() = false

    /** Quiet voices in it come up to loud ones. */
    open val even: Boolean get() = false

    /** How far its two buttons go, in seconds: 10, 15 or 30. */
    open val back: Int get() = 10
    open val ahead: Int get() = 10

    /** It's over this many seconds before its end. */
    open val short: Double get() = 0.0

    abstract suspend fun stream(): Stream

    open fun next(): Play? = null
    open fun before(): Play? = null

    /** Goes on to the next by itself. */
    open val goesOn: Boolean get() = false

    /** What it's waiting for, when it takes long to begin. */
    open val patience: String get() = ""

    /** Every few seconds, and when it stops. */
    open fun at(position: Double, duration: Double) {}
    open fun ended() {}

    /** It isn't what's playing any more: something else is, or nothing. */
    open fun left() {}

    /** Other voices it comes in ("Subtitles", "Dub"): their keys and names, and which it is. */
    open val voices: List<Pair<String, String>> get() = emptyList()
    open val voice: String get() = ""
    open fun with(voice: String): Play? = null

    /** Under the picture. For something to hear, the page. */
    @Composable open fun Below() {}
}

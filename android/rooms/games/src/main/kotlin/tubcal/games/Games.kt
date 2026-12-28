// The Minigames room: chess, for now, in a raked garden. Its Rust half (native/games)
// is the desktop room itself — the rules, the computer's play, the look back, the
// puzzles, and the three ways to a friend — with its properties and callbacks as they
// are there. Here is what it looks like on a phone, and what only a phone has to do.
package tubcal.games

import androidx.annotation.Keep
import androidx.compose.runtime.Composable
import androidx.compose.runtime.State
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Job
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.decodeFromJsonElement
import tubcal.R
import tubcal.core.*
import tubcal.core.Entry
import tubcal.ui.Window

@Keep
object Lib : Rust("games") {
    external override fun open(context: android.content.Context, state: String, cache: String): String
    external override fun call(what: String, body: String): String
}

internal inline fun <reified T> JsonElement.to(): T = Loose.decodeFromJsonElement(this)
private fun JsonObject.of(name: String) = f(name)?.toFloat() ?: 0f

// ── what the room shows, as desktop/modules/games/ui/data.slint has it ───────

/** A piece. It keeps its place in the list for the whole game, so it glides when it moves. `role`: 1 pawn, 2 knight, 3 bishop, 4 rook, 5 queen, 6 king. */
@Serializable
data class Man(val role: Int = 1, val white: Boolean = false, val file: Int = 0, val rank: Int = 0, val gone: Boolean = false, val fallen: Boolean = false)

/** 1 the last move, 2 picked up, 3 it can go there, 4 it can take there, 5 check, 6 a hint, 7 marked by you. */
@Serializable
data class Mark(val kind: Int = 0, val file: Int = 0, val rank: Int = 0)

@Serializable
data class Arrow(val path: String = "", val best: Boolean = false)

@Serializable
data class Said(val number: String = "", val white: String = "", val black: String = "", val white_ply: Int = 0, val black_ply: Int = 0, val white_mark: Int = 0, val black_mark: Int = 0)

@Serializable
data class Remark(val sign: Int = 0, val file: Int = 0, val rank: Int = 0, val ply: Int = 0, val title: String = "", val words: String = "", val note: String = "")

/** `here`: 0 it isn't known, 1 there, 2 not there. */
@Serializable
data class Seat(val name: String = "", val note: String = "", val white: Boolean = false, val taken: List<Int> = emptyList(), val lead: String = "", val turn: Boolean = false, val here: Int = 0, val clock: String = "", val low: Boolean = false)

/** `ended`: 0 it goes on, 1 won, 2 lost, 3 drawn, 4 nobody's. */
@Serializable
data class GameCard(
    val id: String = "", val name: String = "", val how: String = "", val line: String = "", val `when`: String = "", val men: List<Man> = emptyList(), val flipped: Boolean = false,
    val yours: Boolean = false, val asked: Boolean = false, val ended: Int = 0,
)

@Serializable
data class Pastime(val id: String = "", val name: String = "", val words: String = "", val route: String = "", val line: String = "")

@Serializable
data class Friend(val id: String = "", val name: String = "", val note: String = "")

/** One of the room's globals: each property by its name, and its callbacks. */
internal abstract class Global(private val of: String) {
    val takes = HashMap<String, (JsonElement) -> Unit>()

    inline fun <reified T> prop(name: String, first: T): State<T> = mutableStateOf(first).also { s -> takes[name] = { v -> s.value = v.to() } }

    fun take(o: JsonObject) = o.forEach { (k, v) -> takes[k]?.invoke(v) }

    /** Presses go to Rust one after another, in the order they were made. */
    fun does(name: String, vararg a: Any?) = Hands.send { Lib.ask("do", "of" to of, "name" to name, "args" to a.toList()) }
    fun put(name: String, v: Any) = Hands.send { Lib.ask("put", "of" to of, "name" to name, "value" to v) }
}

internal object Table : Global("Table") {
    /** "", play, look or puzzle. */
    val view by prop("view", "")
    val back by prop("back", "")
    val men by prop("men", emptyList<Man>())
    val marks by prop("marks", emptyList<Mark>())
    val arrows by prop("arrows", emptyList<Arrow>())
    val flipped by prop("flipped", false)
    val coords by prop("coords", true)
    val live by prop("live", false)
    val holds by prop("holds", -1)
    val picking by prop("picking", 0)
    val pickingFile by prop("picking_file", 0)
    val spoken by prop("spoken", "")
    val kicker by prop("kicker", "")
    val title by prop("title", "")
    val line by prop("line", "")
    val thinking by prop("thinking", false)
    val typed by prop("typed", "")
    val top by prop("top", Seat())
    val bottom by prop("bottom", Seat())
    val code by prop("code", "")
    val copied by prop("copied", false)
    val asks by prop("asks", "")
    val asksYes by prop("asks_yes", "")
    val said by prop("said", emptyList<Said>())
    val ply by prop("ply", 0)
    val plies by prop("plies", 0)
    val backText by prop("back_text", "")
    val backOff by prop("back_off", false)
    val canDraw by prop("can_draw", false)
    val drawOff by prop("draw_off", false)
    val canResign by prop("can_resign", false)
    val resignText by prop("resign_text", "")
    /** Nobody sits across from you yet. */
    val unanswered get() = code.isNotEmpty() || resignText.startsWith("Take")
    val over by prop("over", false)
    val againText by prop("again_text", "")
    val looked by prop("looked", false)

    /** Below 0: the computer wasn't asked to go through it. */
    val looking by prop("looking", -1f)
    val worths by prop("worths", emptyList<Float>())
    val signs by prop("signs", emptyList<Int>())
    val remark by prop("remark", Remark())
    val hint by prop("puzzle_hint", "")
    val found by prop("puzzle_state", 0)
    val solved by prop("puzzle_solved", "")
    val level by prop("puzzle_level", "")
}

internal object Lobby : Global("Lobby") {
    val headline by prop("headline", "")
    val pastimes by prop("pastimes", emptyList<Pastime>())
    val waiting by prop("waiting", 0)
    val going by prop("going", emptyList<GameCard>())
    val finished by prop("finished", emptyList<GameCard>())
    val more by prop("finished_more", 0)
    val level by prop("level", 3)
    val levelName by prop("level_name", "")
    val side by prop("side", "either")
    val puzzles by prop("puzzles_line", "")
}

internal object Invite : Global("Invite") {
    /** "", code, chat or lichess. */
    val view by prop("view", "")
    val trouble by prop("trouble", "")
    val act by prop("trouble_act", "")
    val name by prop("name", "")
    val side by prop("side", "either")
    val typed by prop("typed", "")
    val pace by prop("pace", "none")
    val note by prop("note", "")
    val bad by prop("bad", false)
    val busy by prop("busy", false)
    val friends by prop("friends", emptyList<Friend>())
    val chosen by prop("chosen", "")
    val account by prop("account", "")
    val linking by prop("linking", false)
}

internal object GameSet : Global("GameSet") {
    val coords by prop("coords", true)
    val dots by prop("dots", true)
    val sounds by prop("sounds", true)
    val garden by prop("garden", true)
    val notices by prop("notices", true)
    val name by prop("name", "")
    val lichess by prop("lichess", "")
    val linking by prop("linking", false)
    val finished by prop("finished", 0)
    val solved by prop("solved", 0)
}

private val faces = listOf(Table, Lobby, Invite, GameSet).associateBy { it::class.simpleName!! }

/** What you press goes to Rust one after another. */
internal object Hands {
    private val line = Channel<suspend () -> Unit>(Channel.UNLIMITED)

    fun send(does: suspend () -> Unit) {
        line.trySend(does)
    }

    fun start() = Core.scope.launch {
        for (does in line) try {
            does()
        } catch (e: Exception) {
            Say.failed(e)
        }
    }
}

/** What only a phone asks. */
object Set {
    private val c = Choices("games")

    /** A small buzz as you put a piece down. */
    var buzz by c("buzz", true)
}

object Games : Module, Reader {
    override val id = "games"
    override val pages = setOf("games", "chess", "chess-puzzles")

    override fun shows(page: String, words: String): Boolean {
        Nav.open(mapOf("Minigames" to "games", "Chess" to "chess", "Chess puzzles" to "chess-puzzles")[page] ?: return false)
        return true
    }
    override val note get() = if (Lobby.waiting > 0) "${Lobby.waiting.coerceAtMost(99)}" else ""

    private const val CHANNEL = "games"
    private val up = CompletableDeferred<Unit>()

    /** Goes up as Tubcal comes back: the pages say again what they show. */
    var turn by mutableIntStateOf(0)
        private set

    override fun init() {
        Post.reader = this
    }

    override suspend fun start() {
        Notices.channel(CHANNEL, "Games with friends")
        Lib.on(Core.scope) { heard(it) }
        Lib.ask("still", "on" to Prefs.still)
        Lib.ask("front", "on" to Core.shown)
        reach()
        Lib.ask("start", "modules" to Modules.here.map { it.id })
        Lib.ask("all")
        Hands.start()
        up.complete(Unit)
        main { follow() }
    }

    private suspend fun heard(e: JsonObject) {
        when (e.s("what")) {
            "face" -> faces.forEach { (name, g) -> if (e.has(name)) g.take(e.obj(name)) }
            "go" -> goes(e.s("route"), e.b("over"))
            "say" -> if (e.b("bad")) Say.bad(e.s("words")) else Say.it(e.s("words"))
            "offer" -> Say.offer(e.s("words"), e.s("label")) { Hands.send { Lib.ask("taken", "n" to e.i("n")) } }
            "notice" -> Notices.show(e.s("route"), Notices.make(CHANNEL, e.s("title"), e.s("body"), e.s("route")).build())
            "copy" -> Window.copy(e.s("text"))
            "wave" -> Sand.wave(e.of("x"), e.of("y"), e.of("strength"))
            "tap" -> if (Core.shown) Wood.tap(e.of("strength"))
            "web" -> signs(e.s("url"))
            "letter" -> letter(e)
            "letters" -> Core.scope.launch { runCatching { Post.carrier?.look(e.s("talk")) }.getOrNull()?.let { came(it) } }
        }
    }

    // ── going about ──

    private fun table(page: String) = page == "chess" || page == "chess-puzzles"

    /** Rust's own idea of where to go: its pages are ours. */
    private fun goes(route: String, over: Boolean) {
        val page = route.substringBefore(':')
        if (route.startsWith("settings")) return Nav.open("modules")
        if (page !in pages) {
            Nav.go(page.substringBefore('-'))
            return Nav.open(route)
        }
        // a notice may have opened the table over another room: then it goes on there
        if (Nav.top.page !in pages) Nav.go(id)
        val top = Nav.top
        when {
            top.route == route -> {}
            // the list is under every table: back to it, and it's put there when it isn't
            route == "chess" -> if (Nav.before?.route == "chess") Nav.back() else if (!table(top.page)) Nav.open("chess") else Nav.replace("chess")
            over || top.arg.isNotEmpty() && table(top.page) || top.page == "chess-puzzles" -> Nav.replace(route)
            else -> {
                if (!table(top.page)) Nav.open("chess")
                Nav.open(route)
            }
        }
    }

    /** The page you're on, so Rust sits down at its table; and what goes on while Tubcal isn't in front. */
    private fun follow() {
        Core.scope.launch {
            snapshotFlow { Nav.top.takeIf { it.page in pages }?.route }.collectLatest { r ->
                // the page that goes is still in sight for a moment
                if (r == null || r.substringAfter(':', "").isEmpty() && r != "chess-puzzles") delay(340)
                Hands.send { if (r == null) Lib.ask("left") else Lib.ask("show", "route" to r) }
            }
        }
        Core.scope.launch { snapshotFlow { Prefs.still }.collectLatest { Lib.ask("still", "on" to it) } }
        Core.scope.launch {
            snapshotFlow { Core.shown }.collectLatest { on ->
                Lib.ask("front", "on" to on)
                if (on) {
                    Waiter.want(id, "", false)
                    if (rested) Lib.ask("wake")
                    rested = false
                    while (true) {
                        delay(60_000)
                        Lib.ask("minute")
                    }
                } else rest()
            }
        }
        // somebody sat down, or the code was taken back: nothing's left to wait for
        Core.scope.launch { snapshotFlow { Nav.top.route to Lobby.waiting }.collectLatest { (r, _) -> if (r.startsWith("chess:") && Core.shown) Notices.gone(r) } }
    }

    private var rested = false

    /**
     * Tubcal isn't in front any more. The lines to friends are closed, for the battery's
     * sake; but you'd go and send a friend the code, and they'd sit down meanwhile. While
     * one waits for that, or for your next move, the lines stay open for a while, with
     * the notice Android wants for it.
     */
    private suspend fun rest() {
        var why = Lib.ask("awake").text()
        if (why.isEmpty()) delay(20_000)
        while (why.isNotEmpty()) {
            Waiter.want(id, if (why == "door") "a friend to sit down" else "moves in your game", true)
            // somebody sitting down makes a game of it, and one that ends is nothing to wait for
            why = withTimeoutOrNull(if (why == "door") 30 * 60_000L else 10 * 60_000L) {
                var now = Lib.ask("awake").text()
                while (now == why) {
                    Lib.events.first()
                    delay(1_000)
                    now = Lib.ask("awake").text()
                }
                now
            }.orEmpty()
        }
        Waiter.want(id, "", false)
        Lib.ask("rest")
        rested = true
    }

    override suspend fun check() {
        withTimeoutOrNull(20_000) { up.await() } ?: return
        val f = Lib.ask("friends")
        // what came through Chat is Chat's to fetch
        if (!f.b("code") && !f.b("lichess") || !rested) return
        Lib.ask("wake")
        delay(if (f.b("code")) 40_000 else 15_000)
        if (!Core.shown) Lib.ask("rest")
    }

    override suspend fun forget() {
        Waiter.want(id, "", false)
        Lib.ask("forget")
    }

    // ── Lichess ──

    private var signing: Job? = null

    /** The browser signs in there; Rust waits at an address on this phone for it to come back. */
    private fun signs(url: String) {
        signing?.cancel()
        signing = Core.scope.launch {
            val j = launch { SigningIn.wait("Lichess", url, "games") { GameSet.lichess.isNotEmpty() } }
            snapshotFlow { GameSet.linking }.first { !it }
            delay(1_500)
            j.cancel()
        }
    }

    // ── letters, through Chat ──

    /** Rust asks who can be reached when it opens the sheet, and wants the answer at once. */
    suspend fun reach() {
        val c = Post.carrier ?: return
        val (trouble, people) = runCatching { c.reach() }.getOrDefault("Chat is still opening. Try again in a moment." to emptyList())
        Lib.ask("carrier", "trouble" to trouble, "people" to people)
    }

    private fun letter(e: JsonObject) = Core.scope.launch {
        val why = try {
            Post.carrier?.send(e.s("talk"), e.at("body"), e.s("words").ifEmpty { null }) ?: throw Trouble("Chat isn't on this phone any more.")
            null
        } catch (t: Exception) {
            t.words()
        }
        Lib.ask("lettered", "n" to e.i("n"), "error" to why)
    }

    override suspend fun came(letters: List<JsonObject>) {
        up.await()
        Lib.ask("letters in", "all" to letters)
    }

    override suspend fun unsent(talk: String, why: String) {
        up.await()
        Lib.ask("unsent", "talk" to talk, "why" to why)
    }

    override fun label(body: JsonObject) = if (body.s("game") == "chess" && body.s("id").isNotEmpty()) "Open the board" else null
    override fun open(letter: JsonObject) = Hands.send { Lib.ask("letter open", "letter" to letter) }

    // ── the window ──

    override fun full(entry: Entry) = entry.arg.isNotEmpty() || entry.page == "chess-puzzles"

    @Composable
    override fun Page(entry: Entry) = when {
        full(entry) -> TablePage(entry)
        entry.page == "chess" -> ChessPage(entry)
        else -> Front(entry)
    }

    @Composable
    override fun Settings() = GamesSettings()

    override fun today(): Waiting? = if (Lobby.waiting == 0) null else Waiting(0) { OnToday() }

    override fun resumes(): List<Resume> = emptyList()

    override suspend fun find(words: String): List<Found> {
        val named = if ("chess".startsWith(words.trim().lowercase()) && words.trim().length > 2) listOf(Found("Chess", "Minigames", icon = R.drawable.ic_origami, sure = 1.3f) { Nav.go(id); Nav.open("chess") }) else emptyList()
        return named + Lib.ask("find", "words" to words).asList.objs().map { x ->
            Found(x.s("title"), x.s("note"), icon = R.drawable.ic_origami, sure = x.of("sure")) { sit(x.s("id")) }
        }
    }

    fun sit(game: String) = goes("chess:$game", false)
}

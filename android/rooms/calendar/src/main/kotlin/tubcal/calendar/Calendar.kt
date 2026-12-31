// The Calendar: every calendar in one place. Its Rust half (native/calendar) is the
// desktop room itself — the accounts and their servers, the line that's typed, the
// editor, the questions, what can be undone — with its properties and callbacks as they
// are there. The pages with days on them are asked for one by one (Leaves.kt), so the
// one beside is ready for a swipe. Reminders are Android's to keep (Bells.kt).
package tubcal.calendar

import android.content.Intent
import androidx.annotation.Keep
import androidx.compose.runtime.Composable
import androidx.compose.runtime.State
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import java.io.File
import java.time.ZoneId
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
object Lib : Rust("calendar") {
    external override fun open(context: android.content.Context, state: String, cache: String): String
    external override fun call(what: String, body: String): String
}

internal inline fun <reified T> JsonElement.read(): T = Loose.decodeFromJsonElement(this)

// ── what the room shows, as desktop/modules/calendar/ui/data.slint has it ────

@Serializable
data class Option(val key: String = "", val label: String = "", val note: String = "")

@Serializable
data class TaskLine(
    /** Over the first of a group. */
    val head: String = "", val id: String = "", val title: String = "", val due: String = "", val late: Boolean = false, val done: Boolean = false,
    val tint: Int = 1, val high: Boolean = false, val repeats: Boolean = false,
)

/** `soon`: "in 20 min". */
@Serializable
data class NextLine(val id: String = "", val title: String = "", val `when`: String = "", val soon: String = "", val tint: Int = 1, val call: String = "")

@Serializable
data class CalLine(
    /** Whose they are, over the first. */
    val head: String = "", val account: String = "", val busy: Boolean = false,
    /** What's wrong with the account. */
    val note: String = "",
    val id: Int = 0, val name: String = "", val tint: Int = 1, val shown: Boolean = false, val fixed: Boolean = false, val trouble: String = "",
)

/** `answer`: 0 none yet, 1 yes, 2 maybe, 3 no. */
@Serializable
data class Guest(val name: String = "", val email: String = "", val answer: Int = 0, val host: Boolean = false, val me: Boolean = false)

@Serializable
data class Peek(
    val id: String = "", val title: String = "", val `when`: String = "", val zone: String = "", val repeats: String = "", val place: String = "",
    val call: String = "", val call_name: String = "", val link: String = "", val notes: String = "", val links: List<String> = emptyList(),
    val calendar: String = "", val tint: Int = 1, val task: Boolean = false, val done: Boolean = false, val guests: List<Guest> = emptyList(), val guest_line: String = "",
    val asks: Boolean = false, val answer: Int = 0, val bells: String = "", val clash: String = "", val trouble: String = "", val fixed: Boolean = false, val marks: String = "",
)

@Serializable
data class Account(
    val id: String = "", val name: String = "", val kind: String = "", val state: String = "", val bad: Boolean = false,
    /** It has to be signed in again. */
    val shut: Boolean = false,
    val busy: Boolean = false, val calendars: List<CalLine> = emptyList(),
)

/** One of the room's globals: each property by its name, and its callbacks. */
internal abstract class Global(private val of: String) {
    val takes = HashMap<String, (JsonElement) -> Unit>()

    inline fun <reified T> prop(name: String, first: T): State<T> = mutableStateOf(first).also { s -> takes[name] = { v -> s.value = v.read() } }

    fun take(o: JsonObject) = o.forEach { (k, v) -> takes[k]?.invoke(v) }

    /** Presses go to Rust one after another, in the order they were made. */
    fun does(name: String, vararg a: Any?) = Hands.send { Lib.ask("do", "of" to of, "name" to name, "args" to a.toList()) }
    fun put(name: String, v: Any) = Hands.send { Lib.ask("put", "of" to of, "name" to name, "value" to v) }
}

/** The desktop's `Calendar`. */
internal object Desk : Global("Calendar") {
    val busy by prop("busy", "")
    val ready by prop("ready", false)

    // the line that's typed, and what it was taken for
    val line by prop("line", "")
    val guess by prop("guess", Slip())
    val guessWhen by prop("guess_when", "")
    val guessMore by prop("guess_more", "")
    val guessed by prop("guessed", false)
    val list by prop("list", emptyList<ListLine>())
    val listNone by prop("list_none", "")

    /** "", peek, edit, calendar or bring: what the page over the days shows (Panel.kt). */
    val panel by prop("panel", "")
    val next by prop("next", emptyList<NextLine>())
    val tasks by prop("tasks", emptyList<TaskLine>())
    val open by prop("tasks_open", 0)
    val done by prop("tasks_done", false)
    val canTask by prop("can_task", false)
    val calendars by prop("calendars", emptyList<CalLine>())
    val peek by prop("peek", Peek())

    // a calendar's own page
    val about by prop("about", CalLine())
    val aboutName by prop("about_name", "")
    val aboutKind by prop("about_kind", "")
    val aboutOwn by prop("about_own", false)
    val aboutRemind by prop("about_remind", false)
    val aboutUsual by prop("about_usual", false)
    val aboutBells by prop("about_bells", "")
    val aboutDayBells by prop("about_day_bells", "")
    val bellChoices by prop("bell_choices", emptyList<Option>())
    val dayBellChoices by prop("day_bell_choices", emptyList<Option>())
    val aboutCount by prop("about_count", 0)

    // a file that's brought in
    val bringFile by prop("bring_file", "")
    val bringWords by prop("bring_words", "")
    val bringInto by prop("bring_into", emptyList<Option>())
    val bringTo by prop("bring_to", "")
    val bringToWords by prop("bring_to_words", "")

    // a question, and what can be done with one thing
    val ask by prop("ask", "")
    val askWords by prop("ask_words", "")
    val askAnswers by prop("ask_answers", emptyList<Option>())
    val askBad by prop("ask_bad", false)
    val menu by prop("here_menu", emptyList<Option>())

    fun open(id: String) = does("open", id)

    /** What can be done with it, in a sheet. */
    fun menu(id: String) = does("menu_at", id, 0, 0, 0, 0)
}

/** What the editor holds. */
internal object Draft : Global("Draft") {
    val fresh by prop("fresh", false)
    val title by prop("title", "")
    val task by prop("task", false)
    val canSwitch by prop("can_switch", false)
    val whole by prop("whole", false)
    val dated by prop("dated", false)
    val day by prop("day", "")
    val dayWords by prop("day_words", "")
    val hour by prop("hour", "")
    val endDay by prop("end_day", "")
    val endDayWords by prop("end_day_words", "")
    val endHour by prop("end_hour", "")
    val long by prop("long", "")
    val zone by prop("zone", "")
    val zoneNote by prop("zone_note", "")
    val zoneFound by prop("zone_found", emptyList<Option>())
    val repeat by prop("repeat", "")
    val repeatWords by prop("repeat_words", "")
    val repeats by prop("repeats", emptyList<Option>())
    val ownRule by prop("own_rule", false)
    val every by prop("every", "")
    val unit by prop("unit", "")
    val weekOn by prop("week_on", emptyList<Boolean>())
    val weekNames by prop("week_names", emptyList<String>())
    val ends by prop("ends", "never")
    val until by prop("until", "")
    val untilWords by prop("until_words", "")
    val count by prop("count", "")
    val calendar by prop("calendar", 0)
    val calendarWords by prop("calendar_words", "")
    val calendarTint by prop("calendar_tint", 1)
    val calendars by prop("calendars", emptyList<Option>())
    val place by prop("place", "")
    val notes by prop("notes", "")
    val link by prop("link", "")
    val guests by prop("guests", emptyList<Guest>())
    val guest by prop("guest", "")
    val people by prop("people", emptyList<Option>())
    val guestNote by prop("guest_note", "")
    val bells by prop("bells", emptyList<Option>())
    val bellChoices by prop("bell_choices", emptyList<Option>())
    val free by prop("free", false)
    val private by prop("private", false)
    val high by prop("high", false)
    val tint by prop("tint", 0)
    val canMeet by prop("can_meet", false)
    val meet by prop("meet", false)
    val clash by prop("clash", "")
    val wrong by prop("wrong", "")
    val all by prop("all", false)

    fun set(k: String, v: String) = does("set", k, v)
    fun set(k: String, on: Boolean) = does("set", k, if (on) "yes" else "no")
    fun typed(k: String, v: String) = does("typed", k, v)
}

internal object Set : Global("CalendarPrefs") {
    val accounts by prop("accounts", emptyList<Account>())
    val own by prop("own", emptyList<CalLine>())
    val feeds by prop("feeds", emptyList<CalLine>())

    /** "" | google | outlook | notion | icloud | fastmail | nextcloud | caldav | feed */
    val form by prop("form", "")
    val address by prop("address", "")
    val login by prop("login", "")
    val password by prop("password", "")
    val client by prop("client", "")
    val secret by prop("secret", "")
    val shared by prop("shared", false)

    /** "" | busy | bad | ok */
    val check by prop("check", "")
    val checkWords by prop("check_words", "")
    val opened by prop("opened", "")
    val weekFrom by prop("week_from", "0")
    val twelve by prop("twelve", false)
    val weekend by prop("weekend", true)
    val numbers by prop("numbers", false)
    val begin by prop("begin", "")
    val till by prop("till", "")
    val long by prop("long", "")
    val every by prop("every", "")
    val zones by prop("zones", emptyList<Option>())
    val zone by prop("zone", "")
    val zoneFound by prop("zone_found", emptyList<Option>())
}

private val faces = mapOf("Calendar" to Desk, "Draft" to Draft, "CalendarPrefs" to Set)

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

/** The computer that has the same calendars, if there's one. */
internal val twin get() = Modules.all.firstNotNullOfOrNull { it.line }?.takeIf { it.same }?.name

object Calendar : Module, Dates {
    override val id = "calendar"
    override val pages = setOf("calendar", PANEL, "calendar-find", ACCOUNT, "calendar-to")

    /** How much is still to come today. */
    private var left by mutableIntStateOf(0)
    override val note get() = if (left > 0) "${left.coerceAtMost(99)}" else ""
    private val up = CompletableDeferred<Unit>()
    private var told by Choices("calendar")("notices", false)

    override suspend fun start() {
        Bells.channel()
        Lib.on(Core.scope) { heard(it) }
        // what waits there from before is dealt with, or never will be
        io { Core.cache(id).resolve("in").deleteRecursively() }
        val first = Lib.ask("start", "modules" to Modules.here.map { it.id }, "zone" to zone(), "front" to Core.shown)
        Lib.ask("front", "on" to Core.shown)
        main { Where.view = first.s("view").ifEmpty { "days" } }
        Lib.ask("all")
        Hands.start()
        up.complete(Unit)
        main { follow() }
        Bells.tell()
    }

    private fun zone() = ZoneId.systemDefault().id

    private suspend fun heard(e: JsonObject) {
        when (e.s("what")) {
            "face" -> faces.forEach { (name, g) -> if (e.has(name)) g.take(e.obj(name)) }
            "new" -> Where.turn++
            "on" -> Where.jump(e.s("view"), e.s("on"))
            "set" -> Where.set(e)
            "left" -> left = e.int("n")
            "bells" -> {
                io { Bells.take(e.list("all")) }
                // asked once, when there's something to be reminded of
                if (e.list("all").isNotEmpty() && Core.shown && !told) {
                    told = true
                    Window.notices()
                }
            }
            "go" -> goes(e.s("route"))
            "say" -> if (e.b("bad")) Say.bad(e.s("words")) else Say.it(e.s("words"))
            "offer" -> Say.offer(e.s("words"), e.s("label")) { Hands.send { Lib.ask("taken", "n" to e.i("n")) } }
            "clear" -> Say.gone()
            "copy" -> Window.copy(e.s("text"))
            "web" -> web(e.s("url"))
            "letter" -> letter(e.obj("letter"))
            "file" -> file(File(e.s("path")), e.s("name"), e.b("share"))
            "pick" -> Bringing.pick(e.list("ends").texts())
        }
    }

    // ── going about ──

    /** Rust's own idea of where to go: its pages are ours. */
    private fun goes(route: String) {
        if (route.startsWith("settings")) return Nav.open("settings:$id")
        if (route.substringBefore(':') != id) return Nav.open(route)
        val busy = Desk.panel.isNotEmpty()
        if (Nav.room != id || Nav.top.route != id) Nav.go(id)
        if (route != id) Core.scope.launch {
            // what's open there closes first, with its page
            if (busy) {
                Desk.does("close_panel")
                delay(150)
            }
            Hands.send { Lib.ask("route", "route" to route) }
        }
    }

    private const val PANEL = "calendar-panel"
    private const val ACCOUNT = "calendar-account"

    private fun follow() {
        // an event, the editor and a calendar's page are one page over the others, there while Rust has it open;
        // connecting an account is another
        there(PANEL, { Desk.does("close_panel") }) { Desk.panel.isNotEmpty() }
        there(ACCOUNT, { Set.does("close") }) { Set.form.isNotEmpty() }
        // the addresses Mail can write from: guests are only invited with one, and it's how you're known among them
        Core.scope.launch {
            snapshotFlow { Modules.all.flatMap { it.letters?.addresses.orEmpty() } }.collect { Lib.ask("mail", "me" to it) }
        }
        // left some other way: by the bar, or for another room
        Core.scope.launch {
            snapshotFlow { Nav.stack(Nav.room).any { it.page == "settings" && it.arg == id || it.page == ACCOUNT } }.collectLatest { Lib.ask("settings", "on" to it) }
        }
        Core.scope.launch {
            snapshotFlow { Core.shown }.collectLatest { on ->
                Lib.ask("front", "on" to on)
                if (on) {
                    Background.once(id, null)
                    Lib.ask("wake")
                    Lib.ask("minute", "zone" to zone())
                    snapshotFlow { Core.minute }.collectLatest { Lib.ask("minute", "zone" to zone()) }
                } else {
                    // a change of yours waits for its Undo: Android may stop Tubcal before it has gone out
                    if (Lib.ask("rest").text() == "true") Background.once(id, Fmt.now() + 12)
                }
            }
        }
    }

    private fun there(page: String, close: () -> Unit, on: () -> Boolean) {
        Core.scope.launch {
            snapshotFlow(on).collectLatest {
                // one thing closes and another opens in the same breath
                if (!it) delay(40)
                if (it && Nav.top.page != page) if (Nav.top.page == "calendar-to") Nav.replace(page) else Nav.open(page)
                if (!it && Nav.top.page == page) Nav.back()
            }
        }
        // left some other way (the bar, a link, a notice): Rust hears of it, or the page wouldn't come the next time
        Core.scope.launch {
            var was = false
            snapshotFlow { Nav.top.page == page }.collect { here ->
                if (was && !here) {
                    Nav.drop(page)
                    if (on()) close()
                }
                was = here
            }
        }
    }

    override suspend fun check() {
        withTimeoutOrNull(20_000) { up.await() } ?: return
        Lib.ask("check")
        Lib.ask("bells")
    }

    override suspend fun noticed(what: String, arg: String, words: String) {
        Bells.pressed(what, arg)
        withTimeoutOrNull(8_000) { up.await() } ?: return
        Bells.tell()
    }

    /** What was done with reminders, once Rust is there to hear it. */
    suspend fun ready() = up.await()

    override suspend fun forget() {
        Bells.forget()
        Background.once(id, null)
        Lib.ask("forget")
    }

    // ── signing in ──

    private var signing: Job? = null

    /** An address to open. While an account is being connected it's the sign-in: Rust waits at an address on this phone. */
    private fun web(url: String) {
        if (Set.check != "busy") return Window.web(url)
        signing?.cancel()
        signing = Core.scope.launch {
            val who = when (Set.form) { "google" -> "Google"; "outlook" -> "Microsoft"; "notion" -> "Notion"; else -> "your calendar" }
            val j = launch { SigningIn.wait(who, url, ACCOUNT) { Set.check != "busy" && Set.check != "bad" } }
            snapshotFlow { Set.check }.first { it != "busy" }
            delay(1_500)
            j.cancel()
        }
    }

    // ── letters, through Mail ──

    private suspend fun letter(l: JsonObject) = try {
        val from = Modules.all.firstNotNullOfOrNull { it.letters } ?: throw Trouble("Mail is no longer installed on this phone, so the guests weren't told.")
        from.send(l)
    } catch (e: Exception) {
        Say.failed(e)
    }

    override suspend fun look(ics: String, me: List<String>, from: String): JsonObject? {
        up.await()
        return Lib.ask("invite look", "ics" to ics, "me" to me, "from" to from) as? JsonObject
    }

    override suspend fun put(ics: String, me: List<String>, say: String) {
        up.await()
        Lib.ask("invite put", "ics" to ics, "me" to me, "say" to say)
    }

    override fun open(ics: String) = Hands.send { Lib.ask("invite open", "ics" to ics) }
    override val dates: Dates get() = this
    override val turn get() = Where.turn

    // ── files ──

    private suspend fun file(f: File, name: String, share: Boolean) {
        if (share) return Files.share(f, name, "text/calendar")
        Files.keep(f, name, if (name.endsWith(".ics")) "text/calendar" else "")
        Say.it("Saved in Downloads: $name")
    }

    /** The calendars that are only on the phone and the computer. */
    override val shares: List<Shared> = listOf("calendars", "items").map { Half("calendar.$it") }

    private class Half(override val kind: String) : Shared {
        override suspend fun all() = Lib.ask("shares", "kind" to kind).asObj.mapValues { it.value.asObj }
        override suspend fun take(changes: Map<String, JsonObject?>) {
            Lib.ask("take", "kind" to kind, "changes" to changes)
        }
    }

    override fun link(intent: Intent): Boolean {
        val u = intent.data
        if (u != null && address(u.toString())) return true
        if (intent.component?.className != "tubcal.calendar.Opened") return false
        @Suppress("DEPRECATION")
        val from = u ?: intent.getParcelableExtra<android.net.Uri>(Intent.EXTRA_STREAM) ?: return false
        Nav.go(id)
        Bringing.take(from)
        return true
    }

    override fun address(url: String): Boolean {
        if (!url.startsWith("webcal:", true) && !url.startsWith("webcals:", true)) return false
        Hands.send { Lib.ask("subscribe", "url" to url) }
        Nav.go(id)
        return true
    }

    // ── the window ──

    override fun full(entry: Entry) = entry.page == PANEL

    @Composable
    override fun Page(entry: Entry) = when (entry.page) {
        PANEL -> PanelPage()
        "calendar-find" -> FindPage(entry)
        ACCOUNT -> AccountPage()
        "calendar-to" -> To(entry)
        else -> Front(entry)
    }

    @Composable
    override fun Settings() = CalendarSettings()

    /** A question, or what can be done with one thing: over whichever page is there. */
    override val over get() = Desk.ask.isNotEmpty() || Desk.menu.isNotEmpty()
    override val covers get() = false

    @Composable
    override fun Over() = Asking()

    override fun today(): Waiting? {
        if (Desk.next.none { it.today } && Desk.tasks.now().isEmpty()) return null
        return Waiting(1) { OnToday() }
    }

    override fun shows(page: String, words: String): Boolean {
        val view = mapOf("Day" to "day", "Week" to "week", "Month" to "month", "Year" to "year", "Agenda" to "agenda", "List" to "agenda")[page]
        when {
            page == "Tasks" -> Where.tasks = true
            view != null -> Where.go(view)
            page != "Calendar" -> return false
        }
        Nav.go(id)
        if (words.isNotBlank() && page == "Calendar") Nav.open("calendar-find:$words")
        return true
    }

    override suspend fun find(words: String): List<Found> {
        up.await()
        return Lib.ask("find", "words" to words).asList.objs().map { x ->
            Found(x.s("title"), x.s("note"), icon = R.drawable.ic_calendar_days, sure = if (x.b("ahead")) 1.1f else 0.8f) {
                Nav.go(id)
                Desk.open(x.s("key"))
            }
        }
    }
}

/** An hour alone, or "until": it's today's. Another day has its name before it. */
internal val NextLine.today get() = soon.isNotEmpty() || `when`.firstOrNull()?.isDigit() == true

/** What's late and what's due today: a heading stands over the first of each. */
internal fun List<TaskLine>.now(): List<TaskLine> {
    var head = ""
    return filter {
        if (it.head.isNotEmpty()) head = it.head
        head == "Late" || head == "Today"
    }
}

/** A notice's page: it only says where to go. */
@Composable
private fun To(e: Entry) = androidx.compose.runtime.LaunchedEffect(e) {
    if (e.arg.isEmpty()) return@LaunchedEffect Unit.also { Nav.back() }
    Calendar.ready()
    Desk.open(e.arg)
    delay(2_500)
    // it isn't there any more
    if (Nav.top === e) Nav.back()
}

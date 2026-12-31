// The calendar's own page: where you are in the year, the ways to look at it, the days,
// and one button to write something down.
package tubcal.calendar

import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.PagerState
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.focus.focusProperties
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import java.time.LocalDate
import java.time.format.DateTimeFormatter
import java.util.Locale
import kotlin.math.abs
import kotlinx.coroutines.flow.drop
import tubcal.R
import tubcal.core.Core
import tubcal.core.Entry
import tubcal.core.Nav
import tubcal.core.asObj
import tubcal.core.to
import tubcal.ui.*

private val views get() = listOf("day" to "Day", "days" to "${Where.days} days", "week" to "Week", "month" to "Month", "year" to "Year", "agenda" to "List", "tasks" to "Tasks")

private fun words(pattern: String, d: LocalDate) = d.format(DateTimeFormatter.ofPattern(pattern, Locale.UK))

@Composable
internal fun Front(e: Entry) {
    var leaf by remember { mutableStateOf(false) }
    var more by remember { mutableStateOf(false) }
    var write by remember { mutableStateOf(false) }
    val at = if (Where.tasks) "tasks" else Where.view
    // pressed again: to today
    Again(e) { Where.to(LocalDate.now()) }
    BackHandler(Moving.now != null || Moving.hole != null) { Moving.stop() }
    Box(Modifier.fillMaxSize()) {
        Column(Modifier.fillMaxSize().statusBarsPadding()) {
            val head: @Composable (Modifier) -> Unit = { m -> Head(at, m, { leaf = true }) { more = true } }
            val tabs: @Composable (Modifier) -> Unit = { m ->
                Tabs(views.map { Tab(it.second) }, views.indexOfFirst { it.first == at }.coerceAtLeast(0), modifier = m) { i ->
                    Moving.stop()
                    if (views[i].first == "tasks") Where.tasks = true else Where.go(views[i].first)
                }
            }
            // a phone held wide has little height: one line for both
            val rule = ink.rule
            if (low()) Row(Modifier.drawBehind { drawRect(rule, Offset(0f, size.height - 1.dp.toPx()), Size(size.width, 1.dp.toPx())) }, verticalAlignment = Alignment.CenterVertically) {
                head(Modifier.weight(1f))
                tabs(Modifier.weight(1.2f))
            } else {
                head(Modifier)
                tabs(Modifier)
            }
            Box(Modifier.weight(1f).fillMaxWidth()) {
                key(at) {
                    when (at) {
                        "tasks" -> TasksPage(e)
                        "agenda" -> ListPage(e)
                        "month" -> Turning(at) { pager -> HorizontalPager(pager, Modifier.fillMaxSize(), beyondViewportPageCount = 1, key = { it }) { i -> Leafed(pager, i) { MonthPage(i, pager) } } }
                        "year" -> Turning(at) { pager -> HorizontalPager(pager, Modifier.fillMaxSize(), key = { it }) { YearPage(it) } }
                        else -> Turning(at) { pager -> Hours(at, pager) }
                    }
                }
            }
        }
        val lifted = Moving.now
        AnimatedVisibility(lifted == null, Modifier.align(Alignment.BottomEnd).padding(18.dp), enter = fadeIn() + slideInVertically { it / 2 }, exit = fadeOut() + slideOutVertically { it / 2 }) { Write { write = true } }
        AnimatedVisibility(lifted != null, Modifier.align(Alignment.BottomCenter).padding(12.dp), enter = fadeIn() + slideInVertically { it / 2 }, exit = fadeOut() + slideOutVertically { it / 2 }) { MoveBar() }
    }
    Window.Foot(if (Moving.now != null) 76.dp else 68.dp)
    if (leaf) LeafSheet { leaf = false }
    if (more) MoreSheet { more = false }
    if (write) WriteSheet(at == "tasks") { write = false }
    Showing.day?.let { DaySheet(it) }
}

/** The pages of a view, that begin where you are and tell where you went. */
@Composable
private fun Turning(view: String, content: @Composable (PagerState) -> Unit) {
    val pager = rememberPagerState(Where.page(Where.on, view)) { 2 * Where.MIDDLE }
    val still = LocalStill.current
    val asked = Where.asked
    LaunchedEffect(view, asked, Where.from) {
        val p = Where.page(Where.on, view)
        if (p == pager.currentPage) return@LaunchedEffect
        if (!still && abs(p - pager.currentPage) <= 2) pager.animateScrollToPage(p) else pager.scrollToPage(p)
    }
    LaunchedEffect(pager) {
        snapshotFlow { pager.settledPage }.drop(1).collect { i ->
            Moving.hole = null
            if (Where.page(Where.on, view) != i) {
                Where.on = Where.day(i, view)
                Where.tell()
            }
        }
    }
    content(pager)
}

/** A page beside the one you see is ready, but a keyboard doesn't go into it: the pages would turn. */
@Composable
internal fun Leafed(pager: PagerState, page: Int, content: @Composable () -> Unit) =
    Box(Modifier.fillMaxSize().focusProperties { onEnter = { if (page != pager.settledPage) cancelFocusChange() } }.focusGroup()) { content() }

/** A phone held wide: what stands over the days is kept low. */
@Composable
internal fun low() = LocalConfiguration.current.screenHeightDp < 480

/** Where you are: pressed, the month's leaf with its days. */
@Composable
private fun Head(at: String, modifier: Modifier, open: () -> Unit, more: () -> Unit) = Row(modifier.fillMaxWidth().padding(start = 12.dp, end = 6.dp, top = if (low()) 0.dp else 12.dp, bottom = if (low()) 0.dp else 4.dp), verticalAlignment = if (low()) Alignment.CenterVertically else Alignment.Bottom) {
    val on = Where.on
    val shown = if (at == "tasks" || at == "agenda") null else leaf(at, asked(at, on), if (at == "month") Where.lines else 0, least(at))
    val away = at != "tasks" && at != "agenda" && LocalDate.now().let { it.toString() < (shown?.first ?: on.toString()) || it.toString() > (shown?.last ?: on.toString()) }
    Column(Modifier.weight(1f)) {
        val kicker = when {
            Desk.busy.isNotEmpty() -> Desk.busy
            at == "tasks" -> if (Desk.open == 1) "1 to do" else "${Desk.open} to do"
            shown != null -> "${shown.season}  ·  ${shown.happening}"
            else -> words("EEEE d MMMM", LocalDate.now())
        }
        // an account that wants something, or the first way in
        val asks = Desk.busy.isNotEmpty() && Desk.busy != "Syncing…"
        if (!low()) Text(kicker, Modifier.press(RoundedCornerShape(Round.s), on = asks, label = "Settings") { Nav.open("settings:calendar") }.padding(horizontal = 8.dp, vertical = if (asks) 6.dp else 0.dp), if (asks) ink.ink2 else ink.ink3, style = Type.tiny, maxLines = 1, overflow = TextOverflow.Ellipsis)
        Row(Modifier.press(RoundedCornerShape(Round.m), on = at != "tasks", label = "Choose a day", does = open).padding(horizontal = 8.dp, vertical = 2.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
            val title = if (at == "tasks") "Tasks" else shown?.title ?: words("MMMM", on)
            val year = if (at == "tasks") "" else shown?.year ?: "${on.year}"
            // without room for both, the year goes
            var fits by remember(title, year) { mutableStateOf(true) }
            Text(title, Modifier.semantics { heading() }, ink.ink, style = if (low()) Type.h3 else Type.h2, maxLines = 1, overflow = TextOverflow.Ellipsis)
            if (year.isNotEmpty() && fits) Text(year, Modifier.weight(1f, false), ink.ink4, style = if (low()) Type.h3 else Type.h2, maxLines = 1, softWrap = false, onTextLayout = { if (it.hasVisualOverflow) fits = false })
            if (at != "tasks") Glyph(R.drawable.ic_chevron_down, 18.dp, ink.ink3, Modifier.padding(top = 4.dp))
        }
    }
    if (away) Box(Modifier.size(44.dp).press(CircleShape) { Where.to(LocalDate.now()) }.semantics { contentDescription = "Today" }, Alignment.Center) { Number("${LocalDate.now().dayOfMonth}", true, ink.ink2, 32.dp) }
    RoundButton(R.drawable.ic_search, "Search") { Nav.open("calendar-find") }
    RoundButton(R.drawable.ic_ellipsis, "Calendars and more", does = more)
}

/** The day a page is asked for by: the same for every day on it, so a page is only fetched once. */
internal fun asked(view: String, d: LocalDate): LocalDate = when (view) {
    "month" -> d.withDayOfMonth(1)
    "year" -> LocalDate.of(d.year, 1, 1)
    "day" -> d
    else -> Where.day(Where.page(d, view), view)
}

/** The shortest a slip is drawn, in hours: a name still fits. */
internal fun least(view: String) = if (view == "month" || view == "year") 0.25f else (22f / Where.hour).coerceIn(0.2f, 0.75f).let { (it * 20).toInt() / 20f }

@Composable
private fun Write(does: () -> Unit) = Box(Modifier.shadow(10.dp, CircleShape).background(ink.paper, CircleShape).size(54.dp).press(CircleShape, does = does).semantics { contentDescription = "New event or task" }, Alignment.Center) {
    Glyph(R.drawable.ic_plus, 22.dp, ink.paperInk)
}

// ── a line to write ─────────────────────────────────────────────────────────

/** "Dentist tuesday 3pm": what it's taken for stands under it as you write. */
@Composable
private fun WriteSheet(task: Boolean, gone: () -> Unit) {
    var sent by remember { mutableStateOf(false) }
    Sheet({ if (!sent) Desk.does("leave_line"); gone() }) { close -> WriteLine(task) { sent = it; close {} } }
}

@Composable
private fun WriteLine(task: Boolean, away: (sent: Boolean) -> Unit) {
    LaunchedEffect(Unit) { Desk.does("mode", "add") }
    val line = typed(Desk.line) { t -> Desk.put("line", t); Desk.does("typed", t) }
    fun enter(details: Boolean) {
        if (task) Desk.does("add_task", line.text) else Desk.does("enter", details)
        away(!task)
    }
    Column(Modifier.fillMaxWidth().padding(horizontal = Gap.edge).padding(bottom = 6.dp), Arrangement.spacedBy(12.dp)) {
        Field(line.text, line::type, hint = if (task) "Water the plants friday" else "Dentist tuesday 3pm", icon = R.drawable.ic_plus, action = ImeAction.Done, open = true) { if (line.text.isNotBlank()) enter(false) }
        if (!task) {
            val g = Desk.guess
            val known = Desk.guessed && line.text.isNotBlank()
            Row(Modifier.fillMaxWidth().heightIn(min = 46.dp).height(IntrinsicSize.Min).padding(horizontal = 4.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
                if (known) {
                    Box(Modifier.width(3.dp).fillMaxHeight().background(tint(g.tint).mark, CircleShape))
                    Column(Modifier.weight(1f)) {
                        Text(g.title, style = Type.body.copy(fontWeight = FontWeight.W500), maxLines = 1, overflow = TextOverflow.Ellipsis)
                        Facts(Desk.guessWhen, Desk.guessMore, lines = 2, color = ink.ink2)
                    }
                } else Text("With a day, an hour, a place or “every week”, if you like.", color = ink.ink3, style = Type.small)
            }
        }
        Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(8.dp)) {
            if (line.text.isBlank()) {
                Button("New event", Modifier.weight(1f), R.drawable.ic_calendar_days, Kind.Soft, small = true) { away(false); ask("new", false) }
                Button("New task", Modifier.weight(1f), R.drawable.ic_check, Kind.Soft, small = true) { away(false); ask("task", true) }
            } else {
                Button("Add", Modifier.weight(1f), caps = false) { enter(false) }
                if (!task) Button("Details", Modifier.weight(1f), kind = Kind.Line, caps = false) { enter(true) }
            }
        }
    }
}

private fun ask(what: String, task: Boolean) {
    val d = Where.on
    Hands.send { if (what == "task") Lib.ask("task") else Lib.ask("new", "on" to d, "task" to task) }
}

// ── the month's leaf ────────────────────────────────────────────────────────

/** The month's picture, what the almanac says, and the days to go to. */
@Composable
private fun LeafSheet(away: () -> Unit) = Sheet(away) { close ->
    var month by remember { mutableStateOf(Where.on.withDayOfMonth(1)) }
    val of by produceState<Leaf?>(null) { value = leafOf("day", Where.on) }
    Box(Modifier.fillMaxWidth().height(148.dp)) {
        Art(month.monthValue, Modifier.align(Alignment.CenterEnd).fillMaxHeight().aspectRatio(1f).padding(end = 6.dp))
        Column(Modifier.align(Alignment.BottomStart).padding(start = Gap.edge, bottom = 12.dp).fillMaxWidth(0.55f), Arrangement.spacedBy(3.dp)) {
            of?.let {
                Text(it.season, style = Type.h3)
                Text(it.happening, color = ink.ink3, style = Type.small)
            }
        }
    }
    DayPicker(month, Where.on, { month = it }) { d -> close { if (Where.view == "month" || Where.view == "year") Where.go("day", d) else Where.to(d) } }
    Row(Modifier.padding(horizontal = Gap.edge).padding(top = 8.dp, bottom = 4.dp)) { Button("Today", Modifier.fillMaxWidth(), kind = Kind.Line, caps = false) { close { Where.to(LocalDate.now()) } } }
}

/** A small month to choose a day from, with a mark under those that have something. */
@Composable
internal fun DayPicker(month: LocalDate, on: LocalDate?, turn: (LocalDate) -> Unit, pick: (LocalDate) -> Unit) = Column(Modifier.fillMaxWidth().padding(horizontal = 14.dp)) {
    var got by remember { mutableStateOf<SmallMonth?>(null) }
    LaunchedEffect(month, on) { got = Lib.ask("small", "on" to month, "chosen" to on).to() }
    Row(Modifier.padding(start = 6.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(words("MMMM", month), style = Type.h3)
        Text("  ${month.year}", Modifier.weight(1f), ink.ink4, style = Type.h3)
        RoundButton(R.drawable.ic_chevron_left, "The month before") { turn(month.minusMonths(1)) }
        RoundButton(R.drawable.ic_chevron_right, "The month after") { turn(month.plusMonths(1)) }
    }
    val m = got
    Row(Modifier.padding(vertical = 4.dp)) { (m?.heads ?: List(7) { "" }).forEach { Text(it, Modifier.weight(1f), ink.ink3, style = Type.tiny, textAlign = androidx.compose.ui.text.style.TextAlign.Center) } }
    repeat(6) { w ->
        Row {
            repeat(7) { i ->
                val d = m?.days?.getOrNull(w * 7 + i)
                Column(
                    Modifier.weight(1f).height(44.dp).then(if (d == null || d.out) Modifier else Modifier.press(RoundedCornerShape(Round.m)) { date(d.key)?.let(pick) }.semantics { contentDescription = date(d.key)?.let { words("EEEE d MMMM", it) } ?: "" }),
                    Arrangement.Center, Alignment.CenterHorizontally,
                ) {
                    if (d != null && !d.out) {
                        Box(Modifier.size(32.dp).background(if (d.on) ink.paper else androidx.compose.ui.graphics.Color.Transparent, CircleShape), Alignment.Center) {
                            if (d.today) Glyph(R.drawable.ic_enso, 32.dp, ink.shu)
                            Text(d.number, color = if (d.on) ink.paperInk else ink.ink, style = Type.body, maxLines = 1, softWrap = false)
                        }
                        Box(Modifier.padding(top = 2.dp).height(3.dp).width((d.full * 4).dp).background(ink.ink3, CircleShape))
                    }
                }
            }
        }
    }
}

// ── calendars, and what else there is ───────────────────────────────────────

@Composable
private fun MoreSheet(away: () -> Unit) = Sheet(away) { close ->
    SheetTitle("Calendars")
    Desk.calendars.forEach { c -> CalendarLine(c) { close { Desk.does("calendar", c.id) } } }
    Line("New calendar", R.drawable.ic_plus, note = twin?.let { "On this phone and $it" } ?: "Only on this phone") { close { Desk.does("new_calendar") } }
    Rule(Modifier.padding(vertical = 8.dp))
    fun does(k: String) = { close { Desk.does("do", k) } }
    Line("Sync now", R.drawable.ic_refresh_cw, does = does("sync"))
    Line("Copy my free times", R.drawable.ic_clock, does = does("free"))
    Line("Copy these days as words", R.drawable.ic_copy, does = does("print"))
    Line("Import a file…", R.drawable.ic_upload, does = does("import"))
    Line("Save as a file…", R.drawable.ic_download, does = does("export"))
    Line("Accounts and settings", R.drawable.ic_settings) { close { Nav.open("settings:calendar") } }
}

/** Pressed, it's shown or not; held, it's the only one. */
@Composable
private fun CalendarLine(c: CalLine, about: () -> Unit) {
    if (c.head.isNotEmpty()) Row(Modifier.padding(horizontal = Gap.edge).padding(top = 12.dp, bottom = 2.dp), Arrangement.spacedBy(7.dp), Alignment.CenterVertically) {
        Text(c.head, Modifier.weight(1f, false), ink.ink3, style = Type.tiny, maxLines = 1, overflow = TextOverflow.Ellipsis)
        if (c.note.isNotEmpty()) Glyph(R.drawable.ic_triangle_alert, 13.dp, ink.gold, label = c.note)
    }
    Row(
        Modifier.fillMaxWidth().heightIn(min = 48.dp).press(role = androidx.compose.ui.semantics.Role.Checkbox, long = { Desk.does("only", c.id) }) { Desk.does("show_calendar", c.id, !c.shown) }
            .semantics { stateDescriptionOf(c.shown) }.padding(start = Gap.edge, end = 6.dp),
        Arrangement.spacedBy(14.dp), Alignment.CenterVertically,
    ) {
        val t = tint(c.tint)
        Box(Modifier.size(20.dp).background(if (c.shown) t.mark else androidx.compose.ui.graphics.Color.Transparent, RoundedCornerShape(Round.s)).then(Modifier.ring(t.mark)), Alignment.Center) { if (c.shown) Glyph(R.drawable.ic_check, 13.dp, ink.bg) }
        Text(c.name, Modifier.weight(1f), if (c.shown) ink.ink else ink.ink3, maxLines = 1, overflow = TextOverflow.Ellipsis)
        if (c.trouble.isNotEmpty()) Glyph(R.drawable.ic_triangle_alert, 15.dp, ink.gold, label = c.trouble)
        RoundButton(R.drawable.ic_ellipsis, "${c.name}: name, colour and reminders", tint = ink.ink3, does = about)
    }
}

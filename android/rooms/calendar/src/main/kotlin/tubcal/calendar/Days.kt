// The days one under another, for as long as you go on; the tasks; and what's found.
package tubcal.calendar

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import java.time.LocalDate
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import tubcal.R
import tubcal.core.Core
import tubcal.core.Entry
import tubcal.core.Nav
import tubcal.ui.*

/** A day of the list, with its lines. `day` is null for a word between them. */
@Immutable
internal class Block(val key: String, val day: ListLine?, val lines: List<ListLine>)

internal fun blocks(all: List<ListLine>): List<Block> {
    val out = ArrayList<Block>()
    var at = 0
    while (at < all.size) {
        val head = all[at].takeIf { it.kind == "day" }
        val from = if (head != null) at + 1 else at
        var end = from
        while (end < all.size && all[end].kind != "day" && !(end > from && all[end].key in heads)) end++
        // a heading among what's found stands by itself
        if (head == null && all[from].key in heads) out += Block("${all[from].key} $at", null, listOf(all[from])).also { end = from + 1 }
        else out += Block(head?.let { "${it.key} $at" } ?: "- $at", head, all.subList(from, end))
        at = maxOf(end, at + 1)
    }
    return out
}

private val heads = setOf("go", "past", "open")

/** The months of the list, as far as you've gone. */
private class Listing(private val scope: CoroutineScope, from: LocalDate) {
    val months = mutableStateListOf<Pair<Leaf, List<Block>>>()
    private val one = Mutex()
    private var next = from
    private var first = from

    private suspend fun of(d: LocalDate) = leafOf("agenda", d).let { it to blocks(it.list) }

    fun more() = scope.launch {
        if (!one.tryLock()) return@launch
        try {
            Calendar.ready()
            // months without anything are gone over quickly, but not for ever
            repeat(2) {
                val l = of(next)
                next = next.withDayOfMonth(1).plusMonths(1)
                months += l
            }
        } finally {
            one.unlock()
        }
    }

    fun before() = scope.launch {
        one.withLock {
            if (first.dayOfMonth > 1) {
                first = first.withDayOfMonth(1)
                months[0] = of(first)
            } else {
                first = first.minusMonths(1)
                months.add(0, of(first))
            }
        }
    }

    suspend fun again() = one.withLock { months.forEachIndexed { i, (l, _) -> date(l.on)?.let { months[i] = of(it) } } }
}

@Composable
internal fun ListPage(e: Entry) {
    val asked = Where.asked
    val l = e.keep("list $asked") { Listing(it, Where.on) }
    val state = remember(l) { androidx.compose.foundation.lazy.LazyListState(1) }
    val turn = Where.turn
    LaunchedEffect(l) { if (l.months.isEmpty()) l.more() }
    LaunchedEffect(turn) { if (l.months.isNotEmpty()) l.again() }
    More(state) { l.more() }
    Flow(null, state = state, busy = Desk.busy.isNotEmpty(), again = { Desk.does("do", "sync") }, pad = PaddingValues(bottom = 90.dp)) {
        item("before") {
            Box(Modifier.fillMaxWidth().padding(vertical = 6.dp), Alignment.Center) { if (l.months.isNotEmpty()) Button("Earlier", icon = R.drawable.ic_chevron_up, kind = Kind.Quiet, small = true) { l.before() } }
        }
        l.months.forEach { (leaf, days) ->
            val month = leaf.last.take(7)
            item("m$month") { MonthBand(leaf) }
            items(days, { it.key + month }) { b -> DayBlock(b) }
            if (days.isEmpty()) item("n$month") { Text("Nothing on", Modifier.padding(start = 82.dp, top = 4.dp, bottom = 14.dp), ink.ink3, style = Type.small) }
        }
    }
}

@Composable
private fun MonthBand(l: Leaf) = Box(Modifier.fillMaxWidth().height(164.dp)) {
    Art(l.art, Modifier.align(Alignment.CenterEnd).fillMaxHeight().aspectRatio(1f).padding(vertical = 8.dp).offset(x = (-10).dp), 0.85f)
    Column(Modifier.align(Alignment.BottomStart).padding(start = Gap.edge, bottom = 18.dp).fillMaxWidth(0.56f), Arrangement.spacedBy(1.dp)) {
        Text(l.title, style = Type.h2)
        Text(l.year, color = ink.ink4, style = Type.h3)
    }
}

/** The day stands beside its lines. */
@Composable
internal fun DayBlock(b: Block) = Row(Modifier.fillMaxWidth().padding(start = 12.dp, end = 8.dp, bottom = 8.dp)) {
    val d = b.day
    Column(Modifier.width(62.dp).then(if (d != null) Modifier.press(RoundedCornerShape(Round.m), label = "The day by the hour") { date(d.key)?.let { Nav.go("calendar"); Where.go("day", it) } } else Modifier).padding(vertical = 5.dp), horizontalAlignment = Alignment.CenterHorizontally) {
        if (d != null) {
            Number(d.number, d.today, ink.ink, 38.dp)
            Text(d.label, color = if (d.today) ink.shu else ink.ink3, style = Type.kicker, maxLines = 1)
            if (d.note.length > 3) Text(d.note, color = ink.ink4, style = Type.tiny, maxLines = 1)
        }
    }
    Column(Modifier.weight(1f)) {
        b.lines.forEach { l ->
            if (l.kind == "slip") SlipRow(l.slip)
            else Row(Modifier.heightIn(min = if (l.key == "now") 26.dp else 48.dp).padding(start = 10.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
                if (l.key == "now") Dot(size = 5.dp)
                Text(l.label, color = ink.ink3, style = Type.small)
                Text(l.note, color = if (l.key == "now") ink.shu else ink.ink4, style = Type.small)
            }
        }
    }
}

// ── tasks ───────────────────────────────────────────────────────────────────

@Composable
internal fun TasksPage(e: Entry) {
    val all = Desk.tasks
    var words by remember { mutableStateOf("") }
    Flow(e, busy = Desk.busy.isNotEmpty(), again = { Desk.does("do", "sync") }, pad = PaddingValues(bottom = 90.dp)) {
        if (Desk.canTask) item("add") {
            Field(words, { words = it }, Modifier.padding(horizontal = 14.dp).padding(top = 14.dp), hint = "Add a task", icon = R.drawable.ic_plus) {
                if (words.isNotBlank()) Desk.does("add_task", words)
                words = ""
            }
        }
        items(all, { it.id }) { t -> Column(Modifier.animateItem()) { TaskRow(t) } }
        if (all.isEmpty()) item("none") {
            if (Desk.canTask) Empty("Nothing to do", icon = R.drawable.ic_leaf) else Empty("No calendar here takes tasks", "Turn one on, or make a new calendar on this phone.", R.drawable.ic_calendar_days)
        }
        item("done") { Box(Modifier.fillMaxWidth().padding(top = 12.dp), Alignment.Center) { Button(if (Desk.done) "Hide those that are done" else "Show those that are done", kind = Kind.Quiet, small = true) { Desk.does("toggle_done") } } }
    }
}

@Composable
internal fun TaskRow(t: TaskLine, headed: Boolean = true) {
    if (headed && t.head.isNotEmpty()) Kicker(t.head, Modifier.padding(start = Gap.edge, top = 20.dp, bottom = 4.dp), if (t.late) ink.shu else ink.ink3)
    Row(Modifier.fillMaxWidth().press(long = { Desk.menu(t.id) }) { Desk.open(t.id) }.heightIn(min = 50.dp).padding(start = 9.dp, end = Gap.edge), Arrangement.spacedBy(4.dp), Alignment.CenterVertically) {
        TickRing(t.done, t.tint) { Desk.does("tick", t.id) }
        Text(t.title, Modifier.weight(1f).padding(vertical = 8.dp), if (t.done) ink.ink3 else ink.ink, style = Type.body.copy(textDecoration = if (t.done) TextDecoration.LineThrough else null), maxLines = 2, overflow = TextOverflow.Ellipsis)
        if (t.high && !t.done) Text("!", Modifier.padding(horizontal = 4.dp), ink.shu, style = Type.strong)
        if (t.repeats) Glyph(R.drawable.ic_repeat, 12.dp, ink.ink4, Modifier.padding(horizontal = 3.dp), "Repeats")
        Text(t.due, color = if (t.late) ink.shu else ink.ink3, style = Type.small, maxLines = 1)
    }
}

// ── search ──────────────────────────────────────────────────────────────────

@Composable
internal fun FindPage(e: Entry) {
    DisposableEffect(Unit) {
        Desk.does("mode", "find")
        if (e.arg.isNotEmpty()) {
            Desk.put("line", e.arg)
            Desk.does("typed", e.arg)
        }
        onDispose {
            // an event opened from here comes back to what was found
            if (Nav.stack("calendar").none { it === e }) Desk.does("leave_line")
        }
    }
    val line = typed(Desk.line.ifEmpty { e.arg }) { t -> Desk.put("line", t); Desk.does("typed", t) }
    val all = remember(Desk.list) { blocks(Desk.list) }
    Column(Modifier.fillMaxSize().statusBarsPadding().imePadding()) {
        Row(Modifier.fillMaxWidth().padding(start = 6.dp, end = 14.dp, top = 8.dp, bottom = 8.dp), Arrangement.spacedBy(4.dp), Alignment.CenterVertically) {
            RoundButton(R.drawable.ic_arrow_left, "Back") { Nav.back() }
            Search(line.text, line::type, "Search, or a day to go to", Modifier.weight(1f), open = e.arg.isEmpty())
        }
        val state = rememberLazyListState()
        LazyColumn(Modifier.weight(1f), state, PaddingValues(bottom = 30.dp)) {
            itemsIndexed(all, { _, b -> b.key }) { _, b ->
                val h = b.lines.firstOrNull()
                when {
                    b.day != null -> DayBlock(b)
                    h?.key == "go" -> Line(h.label, R.drawable.ic_calendar_days) { date(h.note)?.let { d -> Nav.go("calendar"); if (Where.view == "year") Where.go("day", d) else Where.to(d) } }
                    h != null && h.kind == "note" -> Kicker(h.label, Modifier.padding(start = Gap.edge, top = 18.dp, bottom = 8.dp))
                    else -> Column(Modifier.padding(horizontal = 10.dp)) { b.lines.forEach { SlipRow(it.slip) } }
                }
            }
            if (all.isEmpty() && line.text.isNotBlank()) item("none") { Empty(Desk.listNone, icon = R.drawable.ic_search) }
        }
    }
}

// ── on Today ────────────────────────────────────────────────────────────────

@Composable
internal fun OnToday() = Column {
    tubcal.pages.RoomHead("calendar")
    Desk.next.filter { it.today }.forEach { n ->
        Row(Modifier.fillMaxWidth().press { Nav.go("calendar"); Desk.open(n.id) }.heightIn(min = 54.dp).height(IntrinsicSize.Min).padding(horizontal = Gap.edge), Arrangement.spacedBy(13.dp), Alignment.CenterVertically) {
            Box(Modifier.padding(vertical = 9.dp).width(3.dp).fillMaxHeight().background(tint(n.tint).mark, CircleShape))
            Column(Modifier.weight(1f)) {
                Text(n.title, style = Type.body.copy(fontWeight = FontWeight.W500), maxLines = 1, overflow = TextOverflow.Ellipsis)
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(n.`when`, color = ink.ink3, style = Type.small)
                    if (n.soon.isNotEmpty()) Text(n.soon, color = ink.shu, style = Type.small)
                }
            }
            if (n.call.isNotEmpty()) Button("Join", icon = R.drawable.ic_video, small = true, caps = false) { Window.web(n.call) }
        }
    }
    Desk.tasks.now().take(5).forEach { TaskRow(it.copy(due = if (it.late) it.due else ""), headed = false) }
}

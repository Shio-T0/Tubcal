// A month, with the day you chose under it; and a year of small months.
package tubcal.calendar

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.pager.PagerState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import java.time.LocalDate
import java.time.format.DateTimeFormatter
import java.util.Locale
import kotlinx.serialization.Serializable
import tubcal.R
import tubcal.core.Core
import tubcal.core.to
import tubcal.ui.*

/** One day's things, and what the almanac says of it. */
@Immutable
@Serializable
internal data class OneDay(val key: String = "", val title: String = "", val season: String = "", val happening: String = "", val slips: List<Slip> = emptyList())

@Composable
internal fun oneDay(d: LocalDate): OneDay? {
    var got by remember { mutableStateOf<OneDay?>(null) }
    val turn = Where.turn
    LaunchedEffect(d, turn) {
        Calendar.ready()
        got = Lib.ask("one", "on" to d).to()
    }
    return got?.takeIf { it.key == d.toString() }
}

@Composable
internal fun MonthPage(page: Int, pager: PagerState) = BoxWithConstraints(Modifier.fillMaxSize()) {
    val first = asked("month", Where.day(page, "month"))
    val (_, weeks) = Where.weeks(first)
    val big = LocalDensity.current.fontScale.coerceIn(1f, 1.5f)
    val wide = maxWidth > maxHeight
    // held wide, the day stands beside the month
    val across = if (wide) maxWidth * 0.56f else maxWidth
    val names = (22 * big).dp
    val row = (((if (wide) maxHeight else maxHeight * 0.62f) - names - 4.dp) / weeks).coerceIn(43.dp, 92.dp)
    val top = (27 * big.coerceAtMost(1.2f)).dp
    val line = (14 * big).dp
    // names where two of them fit, else only their colours
    val fit = ((row - top) / line).toInt()
    val named = fit >= 2
    // with colours only, the line that would say how many more isn't drawn
    val lines = if (named) fit else ((row - top) / 5.dp).toInt().coerceIn(1, 3) + 1
    SideEffect { if (page == pager.currentPage) Where.lines = lines }
    val l = leaf("month", first, lines)
    // the day that's chosen, on the month you see; its first beside it
    val chosen = Where.on.takeIf { it.year == first.year && it.month == first.month } ?: Where.day(page, "month")

    @Composable
    fun grid() = Column(Modifier.width(across)) {
        Row(Modifier.fillMaxWidth().height(names), verticalAlignment = Alignment.CenterVertically) {
            l?.heads?.forEachIndexed { i, h ->
                // the numbers of the weeks, if they're wanted, stand before Monday's
                Text(h.take(3), Modifier.weight(1f), ink.ink3, style = Type.kicker.copy(fontSize = 10.sp, letterSpacing = 0.sp), textAlign = TextAlign.Center, maxLines = 1)
            }
        }
        l?.weeks?.forEach { w -> WeekRow(w, chosen, row, top, line, named, lines) }
    }
    if (wide) Row {
        Box(Modifier.verticalScroll(rememberScrollState())) { grid() }
        ChosenDay(chosen, Modifier.weight(1f).fillMaxHeight())
    } else Column {
        grid()
        Rule(Modifier.padding(top = 4.dp))
        ChosenDay(chosen, Modifier.weight(1f).fillMaxWidth())
    }
}

@Composable
private fun WeekRow(w: Week, chosen: LocalDate, tall: Dp, top: Dp, line: Dp, named: Boolean, lines: Int) = Box(Modifier.fillMaxWidth().height(tall)) {
    val rule = ink.rule
    Canvas(Modifier.fillMaxSize()) { drawRect(rule, Offset.Zero, Size(size.width, 1f)) }
    Row(Modifier.fillMaxSize()) {
        w.days.forEachIndexed { i, d ->
            val on = d.key == chosen.toString()
            Box(
                Modifier.weight(1f).fillMaxHeight().padding(1.dp).background(if (on) ink.soft else Color.Transparent, RoundedCornerShape(Round.s)).press(RoundedCornerShape(Round.s)) {
                    val to = date(d.key) ?: return@press
                    if (on) Where.go("day", to) else if (d.out) Where.to(to) else {
                        Where.on = to
                        Where.tell()
                    }
                }.semantics(true) {
                    selected = on
                    val n = w.slips.count { i >= it.x && i < it.x + it.w } + (w.more.getOrNull(i) ?: 0)
                    contentDescription = (date(d.key)?.format(DateTimeFormatter.ofPattern("EEEE d MMMM", Locale.UK)) ?: "") + if (n > 0) ", $n" else ""
                },
                Alignment.TopCenter,
            ) {
                Number(d.number, d.today, if (d.out) ink.ink4 else if (d.past && !d.today) ink.ink3 else if (d.rest && !d.today) ink.ink2 else ink.ink, (top.value - 1).dp)
                if (i == 0 && w.number.isNotEmpty()) Text(w.number, Modifier.align(Alignment.TopStart).padding(start = 2.dp), ink.ink4, style = Type.tiny.copy(fontSize = 8.5.sp, lineHeight = 11.sp))
                val more = w.more.getOrNull(i) ?: 0
                if (more > 0 && named) Text("+$more", Modifier.align(Alignment.BottomCenter), ink.ink3, style = Type.tiny.copy(fontSize = 9.sp, lineHeight = 12.sp), maxLines = 1)
            }
        }
    }
    // these are to be seen: a press is the day's
    val unit = if (named) line else 5.dp
    Placed(if (named) w.slips else w.slips.filter { it.y < lines - 1 }, 7, { unit.roundToPx() }, 1.dp, Modifier.offset(y = top)) { s -> MonthSlip(s, named) }
}

@Composable
private fun MonthSlip(s: Slip, named: Boolean) {
    val c = tint(s.tint)
    val faint = if (s.past || s.look > 0) 0.6f else 1f
    if (!named) return Box(Modifier.fillMaxSize().padding(horizontal = if (s.bar) 1.dp else 9.dp, vertical = 1.dp).graphicsLayer { alpha = faint }.background(c.mark, CircleShape))
    val fg = if (s.bar) c.ink else ink.ink2
    Row(
        Modifier.fillMaxSize().padding(start = 1.dp, bottom = 1.dp).graphicsLayer { alpha = faint }.background(if (s.bar) c.fill else Color.Transparent, RoundedCornerShape(3.dp)).padding(start = if (s.bar) 3.dp else 1.dp),
        Arrangement.spacedBy(2.dp), Alignment.CenterVertically,
    ) {
        if (!s.bar) Box(Modifier.width(2.dp).fillMaxHeight().padding(vertical = 1.dp).background(c.mark, CircleShape))
        Text(s.title, color = fg, style = Type.tiny.copy(fontSize = 9.5.sp, lineHeight = 12.sp, fontWeight = FontWeight.W500), maxLines = 1, softWrap = false, overflow = TextOverflow.Clip)
    }
}

/** The day you chose: what's on. With little on it, the month's picture has room. */
@Composable
private fun ChosenDay(d: LocalDate, modifier: Modifier) = Box(modifier) {
    val one = oneDay(d) ?: return@Box
    if (one.slips.size <= 2) Art(d.monthValue, Modifier.align(Alignment.BottomEnd).padding(end = 84.dp, bottom = 4.dp).fillMaxHeight(0.8f).heightIn(max = 170.dp).aspectRatio(1f), 0.5f)
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(start = 10.dp, end = 10.dp, bottom = 90.dp)) {
        item("day") {
            Column(Modifier.padding(start = 10.dp, end = 10.dp, top = 12.dp, bottom = 6.dp)) {
                Text(one.title, style = Type.h3.copy(fontSize = 19.sp))
                Text("${one.season}  ·  ${one.happening}", color = ink.ink3, style = Type.tiny, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
        items(one.slips, { it.id }) { SlipRow(it, Modifier.animateItem()) }
        if (one.slips.isEmpty()) item("none") { Text("Nothing on", Modifier.padding(horizontal = 10.dp, vertical = 8.dp), ink.ink3, style = Type.small) }
    }
}

/** A day whose things don't fit where they stand. */
internal object Showing {
    var day by mutableStateOf<LocalDate?>(null)
}

@Composable
internal fun DaySheet(d: LocalDate) = Sheet({ Showing.day = null }) { close ->
    val one = oneDay(d)
    if (one != null) {
        SheetTitle(one.title, note = "${one.season}  ·  ${one.happening}")
        one.slips.forEach { s ->
            Box(Modifier.padding(horizontal = 10.dp)) { SlipRow(s) }
        }
        Row(Modifier.padding(horizontal = Gap.edge, vertical = 10.dp)) {
            Button("New event", icon = R.drawable.ic_plus, kind = Kind.Soft, small = true) { close { Hands.send { Lib.ask("new", "on" to d, "task" to false) } } }
        }
    }
}

// ── a year ──────────────────────────────────────────────────────────────────

@Composable
internal fun YearPage(page: Int) = BoxWithConstraints(Modifier.fillMaxSize()) {
    val l = leaf("year", asked("year", Where.day(page, "year"))) ?: return@BoxWithConstraints
    val big = LocalDensity.current.fontScale
    val across = if (maxWidth > 560.dp) 4 else if (big > 1.2f && maxWidth < 380.dp) 2 else 3
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = 10.dp).padding(top = 8.dp, bottom = 90.dp)) {
        l.months.chunked(across).forEach { r ->
            Row { r.forEach { m -> SmallOne(m, Modifier.weight(1f)) } }
        }
    }
}

/** A month among twelve, drawn in one go: its days are shaded by how much is on. */
@Composable
private fun SmallOne(m: SmallMonth, modifier: Modifier) {
    val measure = rememberTextMeasurer(80)
    val c = ink
    val style = Type.tiny.copy(fontSize = 10.sp, lineHeight = 12.sp)
    Column(modifier.press(RoundedCornerShape(Round.m)) { date(m.key)?.let { Where.go("month", if (m.now) Core.today else it) } }.semantics(true) { contentDescription = "${m.name} ${m.year}" }.padding(horizontal = 8.dp, vertical = 9.dp)) {
        Text(m.name, color = if (m.now) c.shu else c.ink, style = Type.h3.copy(fontSize = 16.sp, lineHeight = 21.sp), maxLines = 1)
        val row = with(LocalDensity.current) { 16.sp.toDp() }
        Canvas(Modifier.fillMaxWidth().padding(top = 5.dp).height(row * 6)) {
            val w = size.width / 7
            val h = size.height / 6
            m.days.forEachIndexed { i, d ->
                if (d.out) return@forEachIndexed
                val at = Offset(i % 7 * w, i / 7 * h)
                if (d.full > 0) drawCircle(c.ink.copy(alpha = 0.055f * d.full), minOf(w, h) / 2, at + Offset(w / 2, h / 2))
                if (d.today) drawCircle(c.shu, minOf(w, h) / 2, at + Offset(w / 2, h / 2))
                val t: TextLayoutResult = measure.measure(d.number, style, softWrap = false, maxLines = 1)
                drawText(t, if (d.today) c.bg else if (d.full > 0) c.ink else c.ink3, at + Offset((w - t.size.width) / 2, (h - t.size.height) / 2))
            }
        }
    }
}

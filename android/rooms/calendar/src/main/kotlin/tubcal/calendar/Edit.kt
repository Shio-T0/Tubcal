// An event or a task as it's written. Rust has the draft (desktop's edit.rs): a press
// here sets one thing of it, and whatever follows from that comes back. Nothing is kept
// before "Add" or "Save".
package tubcal.calendar

import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import java.time.LocalDate
import java.time.LocalTime
import kotlinx.coroutines.delay
import tubcal.R
import tubcal.ui.*

@Composable
internal fun EditPage(under: String) = Column(Modifier.fillMaxSize()) {
    val d = Draft
    val away = LocalFocusManager.current
    fun leave() {
        d.does("cancel")
        // back to the event it began from
        if (under.isNotEmpty()) Desk.open(under)
    }
    BackHandler { leave() }
    TopBar((if (d.fresh) "New " else "Edit ") + if (d.task) "task" else "event", back = ::leave) {
        Button(if (d.fresh) "Add" else "Save", Modifier.padding(end = 8.dp), small = true) {
            away.clearFocus()
            d.does("save")
        }
    }
    Column(Modifier.weight(1f).imePadding().verticalScroll(rememberScrollState()).navigationBarsPadding().padding(horizontal = Gap.edge).padding(top = 8.dp, bottom = 40.dp), Arrangement.spacedBy(16.dp)) {
        AnimatedVisibility(d.wrong.isNotEmpty()) { Trouble(d.wrong) }
        Name()
        if (d.canSwitch) Pick(listOf("event" to "Event", "task" to "Task"), if (d.task) "task" else "event") { d.set("kind", it) }
        When()
        if (d.clash.isNotEmpty()) Fact(R.drawable.ic_layers) { Text(d.clash, color = ink.gold, style = Type.small) }
        Column {
            if (!d.task || d.dated) {
                Pressed(R.drawable.ic_repeat, d.repeatWords, "Repeats", d.repeats, d.repeat) { d.set("repeat", it) }
                if (d.ownRule) OwnRule()
            }
            if (d.calendars.size > 1) Pressed(R.drawable.ic_calendar_days, d.calendarWords, "Calendar", d.calendars, "${d.calendar}", d.calendarTint) { d.set("calendar", it) }
            d.bells.forEach { b ->
                Fact(R.drawable.ic_bell, end = { RoundButton(R.drawable.ic_x, "No reminder then", glyph = 15.dp, tint = ink.ink3) { d.set("drop-bell", b.key) } }) { Text(b.label) }
            }
            if ((!d.task || d.dated) && d.bells.size < 5) Pressed(R.drawable.ic_bell, "Add a reminder", "Remind me", d.bellChoices, "", quiet = true) { d.set("bell", it) }
        }
        Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
            if (!d.task) Own("place", d.place, "Place", R.drawable.ic_map_pin)
            Own("notes", d.notes, "Notes", R.drawable.ic_align_left, lines = 7)
        }
        if (!d.task) Guests()
        if (!d.all) Box { Button("More", icon = R.drawable.ic_chevron_down, kind = Kind.Quiet, small = true) { d.set("all", true) } }
        else More()
    }
}

/** What it is: the one large line. */
@Composable
private fun Name() {
    val d = Draft
    val t = typed(d.title) { d.put("title", it); d.typed("title", it) }
    val focus = remember { FocusRequester() }
    val away = LocalFocusManager.current
    LaunchedEffect(Unit) {
        if (d.fresh && d.title.isEmpty()) {
            delay(260)
            runCatching { focus.requestFocus() }
        }
    }
    Column {
        BasicTextField(
            t.text, t::type, Modifier.fillMaxWidth().focusRequester(focus).semantics { contentDescription = "Title" }, textStyle = Type.h2.copy(color = ink.ink), cursorBrush = SolidColor(ink.shu), maxLines = 4,
            keyboardOptions = KeyboardOptions(KeyboardCapitalization.Sentences, imeAction = ImeAction.Done), keyboardActions = androidx.compose.foundation.text.KeyboardActions { away.clearFocus() },
        ) { inner ->
            Box(Modifier.heightIn(min = 46.dp), Alignment.CenterStart) {
                if (t.text.isEmpty()) Text(if (d.task) "What to do" else "What it is", color = ink.ink4, style = Type.h2)
                inner()
            }
        }
        Rule()
    }
}

/** A field that's only the draft's own words. */
@Composable
private fun Own(name: String, said: String, hint: String, icon: Int, lines: Int = 1) {
    val t = typed(said) { Draft.put(name, it) }
    Field(t.text, t::type, hint = hint, icon = icon, lines = lines, grows = lines > 1, type = if (name == "link") KeyboardType.Uri else KeyboardType.Text)
}

/** A line that opens its choices. */
@Composable
private fun Pressed(icon: Int, words: String, title: String, options: List<Option>, on: String, n: Int = 0, quiet: Boolean = false, does: (String) -> Unit) {
    var open by remember { mutableStateOf(false) }
    Fact(icon, title, { open = true }, end = { if (!quiet) Glyph(R.drawable.ic_chevron_down, 16.dp, ink.ink3, Modifier.padding(end = 4.dp)) }) {
        Row(Modifier.heightIn(min = 34.dp), Arrangement.spacedBy(9.dp), Alignment.CenterVertically) {
            if (n > 0) Dot(tint(n).mark, size = 10.dp)
            Text(words, color = if (quiet) ink.ink2 else ink.ink, maxLines = 2, overflow = TextOverflow.Ellipsis)
        }
    }
    if (open) OptionSheet(title, options, { it.key == on }, { open = false }, does)
}

// ── when ────────────────────────────────────────────────────────────────────

@Composable
private fun When() = Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
    val d = Draft
    val dated = !d.task || d.dated
    if (!dated) Box { Button("Give it a day", icon = R.drawable.ic_calendar_days, kind = Kind.Soft, small = true) { d.set("dated", true) } }
    if (dated) Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
        DayCell(if (d.task) "Day" else "From", d.day, d.dayWords, Modifier.weight(1f)) { d.set("day", it) }
        if (!d.whole) HourCell(d.hour) { d.typed("hour", it) }
        if (d.task) RoundButton(R.drawable.ic_x, "No day", tint = ink.ink3) { d.set("dated", false) }
    }
    if (!d.task) Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        DayCell("Until", d.endDay, d.endDayWords, Modifier.weight(1f)) { d.set("end-day", it) }
        if (!d.whole) HourCell(d.endHour) { d.typed("end-hour", it) }
    }
    if (!d.task && !d.whole) Row(Modifier.horizontalScroll(rememberScrollState()), Arrangement.spacedBy(6.dp)) {
        listOf("15" to "15 min", "30" to "30 min", "45" to "45 min", "60" to "1 h", "90" to "1 h 30", "120" to "2 h").forEach { (k, w) -> Chip(w, d.long == k) { d.set("long", k) } }
    }
    if (dated) Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
        Chip(if (d.task) "No hour" else "All day", d.whole, icon = if (d.whole) R.drawable.ic_check else null) { d.set("whole", !d.whole) }
        Spacer(Modifier.weight(1f))
        if (!d.whole) ZonePress()
    }
    if (d.zoneNote.isNotEmpty()) Text(d.zoneNote, color = ink.ink3, style = Type.small)
}

@Composable
private fun Cell(kicker: String, words: String, modifier: Modifier, does: () -> Unit) {
    val shape = RoundedCornerShape(Round.m)
    Column(modifier.background(ink.panel, shape).border(1.dp, ink.rule, shape).press(shape, does = does).padding(horizontal = 14.dp, vertical = 8.dp)) {
        Text(kicker, color = ink.ink3, style = Type.tiny)
        Text(words, style = Type.body.copy(fontWeight = FontWeight.W500), maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

@Composable
private fun DayCell(name: String, key: String, words: String, modifier: Modifier, does: (LocalDate) -> Unit) {
    var open by remember { mutableStateOf(false) }
    Cell(name, words, modifier) { open = true }
    if (open) Sheet({ open = false }) { close ->
        val on = date(key)
        var month by remember { mutableStateOf((on ?: LocalDate.now()).withDayOfMonth(1)) }
        DayPicker(month, on, { month = it }) { close { does(it) } }
    }
}

private fun Draft.set(k: String, d: LocalDate) = set(k, d.toString())

@Composable
private fun HourCell(words: String, does: (String) -> Unit) {
    var open by remember { mutableStateOf(false) }
    Cell("Hour", words, Modifier.widthIn(min = 96.dp)) { open = true }
    if (open) HourSheet("Hour", words, { open = false }, does)
}

/** "15:30", "3:30 pm", "3 pm". */
internal fun hourIn(w: String): LocalTime? {
    val m = Regex("(\\d{1,2})(?:[:.](\\d{2}))?\\s*([ap]m)?", RegexOption.IGNORE_CASE).matchEntire(w.trim()) ?: return null
    var h = m.groupValues[1].toInt()
    if (m.groupValues[3].isNotEmpty()) h = h % 12 + if (m.groupValues[3].lowercase() == "pm") 12 else 0
    return runCatching { LocalTime.of(h, m.groupValues[2].ifEmpty { "0" }.toInt()) }.getOrNull()
}

/** Two presses: the hour, then the minutes. */
@Composable
private fun HourSheet(name: String, now: String, away: () -> Unit, does: (String) -> Unit) = Sheet(away) { close ->
    val was = remember { hourIn(now) ?: LocalTime.of(9, 0) }
    var h by remember { mutableIntStateOf(was.hour) }
    var own by remember { mutableStateOf("") }
    fun done(min: Int) = close { does("%d:%02d".format(java.util.Locale.ROOT, h, min)) }
    SheetTitle(name, note = hour(LocalTime.of(h, was.minute)))
    Column(Modifier.padding(horizontal = 14.dp), Arrangement.spacedBy(4.dp)) {
        for (half in 0..1) {
            if (Where.twelve) Kicker(if (half == 0) "Before noon" else "After noon", Modifier.padding(start = 6.dp, top = 6.dp))
            for (r in 0..1) Row {
                for (i in 0..5) {
                    val n = half * 12 + r * 6 + i
                    Tile(if (Where.twelve) "${(n + 11) % 12 + 1}" else "$n", n == h, Modifier.weight(1f), hour(LocalTime.of(n, 0))) { h = n }
                }
            }
        }
        Rule(Modifier.padding(vertical = 8.dp))
        for (r in 0..1) Row {
            for (i in 0..5) {
                val n = (r * 6 + i) * 5
                Tile(":%02d".format(java.util.Locale.ROOT, n), n == was.minute, Modifier.weight(1f), "$n minutes", quiet = true) { done(n) }
            }
        }
        Field(own, { own = it }, Modifier.padding(horizontal = 6.dp).padding(top = 12.dp, bottom = 4.dp), hint = "Or write it: 13:47") { if (own.isNotBlank()) close { does(own) } }
    }
}

@Composable
private fun Tile(text: String, on: Boolean, modifier: Modifier, label: String, quiet: Boolean = false, does: () -> Unit) {
    val shape = RoundedCornerShape(Round.m)
    Box(modifier.padding(2.dp).height(44.dp).background(if (on && !quiet) ink.paper else if (on) ink.soft else androidx.compose.ui.graphics.Color.Transparent, shape).press(shape, does = does).semantics(true) { contentDescription = label }, Alignment.Center) {
        Text(text, color = if (on && !quiet) ink.paperInk else if (quiet) ink.ink2 else ink.ink, style = Type.h3.copy(fontSize = Type.lead.fontSize), maxLines = 1, softWrap = false)
    }
}

/** Which place's hours these are. */
@Composable
private fun ZonePress() {
    var open by remember { mutableStateOf(false) }
    Row(Modifier.press(CircleShape, label = "Another place's hours") { open = true; Draft.set("zone-open", "") }.heightIn(min = 44.dp).padding(horizontal = 10.dp), Arrangement.spacedBy(7.dp), Alignment.CenterVertically) {
        Glyph(R.drawable.ic_globe, 14.dp, ink.ink3)
        Text(Draft.zone, color = ink.ink2, style = Type.small, maxLines = 1)
    }
    if (open) {
        var chosen by remember { mutableStateOf(false) }
        Sheet({ open = false; if (!chosen) Draft.set("zone-open", "") }, tall = true) { close ->
            var words by remember { mutableStateOf("") }
            SheetTitle("In which place's hours?")
            Field(words, { words = it; Draft.typed("zone", it) }, Modifier.padding(horizontal = Gap.edge), hint = "A town: Tokyo, New York…", icon = R.drawable.ic_search)
            Draft.zoneFound.forEach { z -> Line(z.label, note = z.note) { chosen = true; close { Draft.set("zone", z.key) } } }
        }
    }
}

// ── how it repeats ──────────────────────────────────────────────────────────

@Composable
private fun OwnRule() = Column(Modifier.fillMaxWidth().padding(start = 34.dp, bottom = 8.dp).background(ink.panel, RoundedCornerShape(Round.m)).border(1.dp, ink.rule, RoundedCornerShape(Round.m)).padding(12.dp), Arrangement.spacedBy(12.dp)) {
    val d = Draft
    Row(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
        Text("Every", color = ink.ink2)
        val n = typed(d.every) { d.typed("every", it) }
        Field(n.text, n::type, Modifier.width(64.dp), type = KeyboardType.Number)
        Small("Repeats every", d.unit, listOf("days", "weeks", "months", "years").map { Option(it, it) }, d.unit) { d.set("unit", it) }
    }
    if (d.unit == "weeks") Row(horizontalArrangement = Arrangement.spacedBy(3.dp)) {
        d.weekNames.forEachIndexed { i, w ->
            val on = d.weekOn.getOrElse(i) { false }
            Box(Modifier.weight(1f).height(42.dp).background(if (on) ink.paper else ink.sunken, RoundedCornerShape(Round.s)).press(RoundedCornerShape(Round.s), role = androidx.compose.ui.semantics.Role.Checkbox) { d.set("week-day", "$i") }, Alignment.Center) {
                Text(w.take(2), color = if (on) ink.paperInk else ink.ink2, style = Type.small, maxLines = 1, softWrap = false)
            }
        }
    }
    Row(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
        Text("Ends", color = ink.ink2)
        val ends = listOf(Option("never", "never"), Option("on", "on a day"), Option("after", "after a number of times"))
        Small("Ends", when (d.ends) { "on" -> "on a day"; "after" -> "after"; else -> "never" }, ends, d.ends) { d.set("ends", it) }
    }
    if (d.ends == "on") DayCell("The last day", d.until, d.untilWords, Modifier.fillMaxWidth()) { d.set("until", it) }
    if (d.ends == "after") Row(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
        val n = typed(d.count) { d.typed("count", it) }
        Field(n.text, n::type, Modifier.width(76.dp), type = KeyboardType.Number)
        Text("times", color = ink.ink2)
    }
}

@Composable
private fun Small(title: String, words: String, options: List<Option>, on: String, does: (String) -> Unit) {
    var open by remember { mutableStateOf(false) }
    Row(Modifier.background(ink.sunken, RoundedCornerShape(Round.m)).press(RoundedCornerShape(Round.m)) { open = true }.heightIn(min = 48.dp).padding(horizontal = 14.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
        Text(words, maxLines = 1)
        Glyph(R.drawable.ic_chevron_down, 15.dp, ink.ink3)
    }
    if (open) OptionSheet(title, options, { it.key == on }, { open = false }, does)
}

// ── who comes, and the rest ─────────────────────────────────────────────────

@Composable
private fun Guests() = Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
    val d = Draft
    d.guests.forEach { g -> Person(g) { if (!g.host) RoundButton(R.drawable.ic_x, "Take off", glyph = 15.dp, tint = ink.ink3) { d.does("drop_guest", g.email) } } }
    val t = typed(d.guest) { d.put("guest", it); d.typed("guest", it) }
    Field(t.text, t::type, hint = "Invite: a name or an address", icon = R.drawable.ic_user_plus, type = KeyboardType.Email) { if (t.text.isNotBlank()) d.does("add_guest", t.text) }
    d.people.forEach { p -> Line(p.label, note = p.note) { d.does("add_guest", p.key) } }
    if (d.guestNote.isNotEmpty()) Text(d.guestNote, Modifier.padding(top = 4.dp), ink.ink3, style = Type.small)
}

@Composable
private fun More() = Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
    val d = Draft
    Own("link", d.link, "Link", R.drawable.ic_link)
    // these reach the page's edges, as in Settings
    Column(Modifier.fillMaxWidth().background(ink.panel, RoundedCornerShape(Round.l)).border(1.dp, ink.rule, RoundedCornerShape(Round.l)).padding(vertical = 4.dp)) {
        if (!d.task) Switch("Leaves the time free", value = d.free) { d.set("free", it) }
        if (d.task) Switch("Important", value = d.high) { d.set("high", it) }
        Switch("Private", value = d.private) { d.set("private", it) }
        if (d.canMeet) Switch("With a video call", value = d.meet) { d.set("meet", it) }
    }
    Palette(d.tint, true, d.calendarTint, Modifier.offset(x = (-11).dp)) { d.set("tint", "$it") }
}

// The page over the days: one event or task, the editor (Edit.kt), a calendar's own
// page, or a file that's brought in. Rust says which (`Desk.panel`). And what may lie
// over any page: a question, or what can be done with one thing.
package tubcal.calendar

import android.content.Intent
import android.net.Uri
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay
import tubcal.R
import tubcal.core.Core
import tubcal.core.Nav
import tubcal.ui.*

private fun close() = Desk.does("close_panel")

@Composable
internal fun PanelPage() {
    // while the page goes away it still shows what it showed
    val last = remember { mutableStateOf(Desk.panel) }
    val now = Desk.panel
    var under by remember { mutableStateOf("") }
    if (now.isNotEmpty() && now != last.value) {
        under = if (now == "edit" && last.value == "peek") Desk.peek.id else ""
        last.value = now
    }
    BackHandler { close() }
    LaunchedEffect(Unit) {
        Calendar.ready()
        delay(700)
        // Tubcal was closed with this page open
        if (Desk.panel.isEmpty() && Nav.top.page == "calendar-panel") Nav.back()
    }
    when (last.value) {
        "peek" -> PeekPage(Desk.peek)
        "edit" -> EditPage(under)
        "calendar" -> AboutPage()
        "bring" -> BringPage()
    }
}

// ── an event ────────────────────────────────────────────────────────────────

@Composable
private fun PeekPage(p: Peek) = Column(Modifier.fillMaxSize()) {
    var more by remember { mutableStateOf(false) }
    TopBar(if (p.task) "Task" else "Event", 0f, back = ::close) {
        if (!p.fixed) RoundButton(R.drawable.ic_pencil, "Edit") { Desk.does("edit", p.id) }
        if (!p.fixed) RoundButton(R.drawable.ic_trash_2, "Delete") { Desk.does("remove", p.id) }
        RoundButton(R.drawable.ic_ellipsis, "More") { more = true }
    }
    Column(Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(horizontal = Gap.edge).padding(bottom = 30.dp).navigationBarsPadding(), Arrangement.spacedBy(20.dp)) {
        Row(Modifier.height(IntrinsicSize.Min).padding(top = 6.dp), Arrangement.spacedBy(if (p.task) 6.dp else 15.dp)) {
            if (p.task) TickRing(p.done, p.tint, Modifier.offset(x = (-10).dp, y = (-4).dp)) { Desk.does("tick", p.id) }
            else Box(Modifier.width(4.dp).fillMaxHeight().background(tint(p.tint).mark, CircleShape))
            Column(Modifier.weight(1f), Arrangement.spacedBy(6.dp)) {
                Title(p.title, Type.h2, lines = 8)
                Text(p.`when`, color = ink.ink2, style = Type.lead)
                if (p.zone.isNotEmpty()) Text(p.zone, color = ink.ink3, style = Type.small)
            }
        }
        if (p.trouble.isNotEmpty()) Column(Modifier.fillMaxWidth().background(ink.shuSoft, RoundedCornerShape(Round.m)).padding(14.dp), Arrangement.spacedBy(10.dp)) {
            Text(p.trouble, style = Type.small)
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Button("Try again", kind = Kind.Soft, small = true) { Desk.does("try_again", p.id) }
                Button("Take the server's", kind = Kind.Line, small = true) { Desk.does("drop_mine", p.id) }
            }
        }
        if (p.asks) Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
            Text("Are you coming?", color = ink.ink2, style = Type.small)
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                listOf("Yes", "Maybe", "No").forEachIndexed { i, w -> Button(w, Modifier.weight(1f), kind = if (p.answer == i + 1) Kind.Paper else Kind.Line, small = true, caps = false) { Desk.does("answer", p.id, i + 1) } }
            }
        }
        if (p.clash.isNotEmpty()) Fact(R.drawable.ic_layers) { Text(p.clash, color = ink.gold, style = Type.body) }
        if (p.call.isNotEmpty()) Button(p.call_name.ifEmpty { "Join" }, Modifier.fillMaxWidth(), R.drawable.ic_video, caps = false) { Window.web(p.call) }
        Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
            if (p.place.isNotEmpty()) Fact(R.drawable.ic_map_pin, "On the map", { map(p.place) }) { Text(p.place, color = ink.ink2) }
            if (p.repeats.isNotEmpty()) Fact(R.drawable.ic_repeat) { Text(p.repeats, color = ink.ink2) }
            if (p.bells.isNotEmpty()) Fact(R.drawable.ic_bell) { Text(p.bells, color = ink.ink2) }
            Fact(R.drawable.ic_calendar_days) {
                Row(horizontalArrangement = Arrangement.spacedBy(9.dp), verticalAlignment = Alignment.CenterVertically) {
                    Dot(tint(p.tint).mark, size = 9.dp)
                    Text(p.calendar, color = ink.ink2)
                }
            }
            if (p.marks.isNotEmpty()) Fact(R.drawable.ic_info) { Text(p.marks, color = ink.ink2) }
            if (p.link.isNotEmpty()) Fact(R.drawable.ic_link, "Open the link", { Window.follow(p.link) }) { Text(p.link, color = ink.ink, maxLines = 1, overflow = TextOverflow.Ellipsis) }
        }
        if (p.notes.isNotEmpty()) Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
            Rule()
            SelectionContainer { Text(p.notes, color = ink.ink2) }
            p.links.forEach { l ->
                Row(Modifier.fillMaxWidth().press(RoundedCornerShape(Round.s)) { Window.follow(l) }.heightIn(min = 40.dp), Arrangement.spacedBy(9.dp), Alignment.CenterVertically) {
                    Glyph(R.drawable.ic_external_link, 14.dp, ink.ink3)
                    Text(l, color = ink.ink, style = Type.small, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
            }
        }
        if (p.guests.isNotEmpty()) Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Rule(Modifier.padding(bottom = 8.dp))
            Text(p.guest_line, color = ink.ink3, style = Type.small)
            p.guests.forEach { Person(it) }
        }
    }
    if (more) Sheet({ more = false }) { done ->
        SheetTitle(p.title)
        Line("Copy as words", R.drawable.ic_copy) { done { Desk.does("copy", p.id) } }
        if (!p.fixed) Line("Make a copy", R.drawable.ic_layers) { done { Desk.does("again", p.id) } }
        Line("Share as a file", R.drawable.ic_share) { done { Desk.does("to_file", p.id) } }
    }
}

/** The phone's own map app; without one, the map on the web. */
private fun map(place: String) {
    val i = Intent(Intent.ACTION_VIEW, Uri.parse("geo:0,0?q=" + Uri.encode(place))).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
    if (runCatching { Core.app.startActivity(i) }.isFailure) Desk.does("map", place)
}

/** Something known, behind its sign. */
@Composable
internal fun Fact(icon: Int, label: String = "", does: (() -> Unit)? = null, top: Boolean = false, end: @Composable () -> Unit = {}, content: @Composable () -> Unit) = Row(
    Modifier.fillMaxWidth().then(if (does != null) Modifier.press(RoundedCornerShape(Round.s), label = label, does = does) else Modifier).heightIn(min = 38.dp).padding(vertical = 5.dp),
    Arrangement.spacedBy(16.dp), if (top) Alignment.Top else Alignment.CenterVertically,
) {
    Glyph(icon, 18.dp, ink.ink3, Modifier.padding(top = if (top) 14.dp else 0.dp))
    Box(Modifier.weight(1f)) { content() }
    end()
}

@Composable
internal fun Person(g: Guest, end: @Composable () -> Unit = {}) = Row(Modifier.fillMaxWidth().heightIn(min = 38.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
    val yes = g.answer == 1
    val no = g.answer == 3
    Box(Modifier.size(19.dp).background(if (yes) ink.moss else Color.Transparent, CircleShape).border(if (yes) 0.dp else 1.3.dp, if (yes) Color.Transparent else if (no) ink.shu else ink.ink4, CircleShape), Alignment.Center) {
        if (yes) Glyph(R.drawable.ic_check, 12.dp, ink.bg, label = "Coming")
        if (no) Glyph(R.drawable.ic_x, 11.dp, ink.shu, label = "Not coming")
        if (g.answer == 2) Text("?", color = ink.ink3, style = Type.tiny.copy(fontWeight = FontWeight.W700))
    }
    Text(if (g.me) "You" else g.name.ifEmpty { g.email }, Modifier.weight(1f, !g.host), if (no) ink.ink3 else ink.ink2, maxLines = 1, overflow = TextOverflow.Ellipsis)
    if (g.host) Text("organiser", color = ink.ink4, style = Type.small)
    end()
}

// ── a calendar ──────────────────────────────────────────────────────────────

@Composable
private fun AboutPage() = Column(Modifier.fillMaxSize()) {
    val c = Desk.about
    var name by remember(c.id) { mutableStateOf(Desk.aboutName) }
    var sure by remember { mutableStateOf(false) }
    val said = Desk.aboutName
    LaunchedEffect(said) { name = said }
    fun keep() {
        if (name.isNotBlank() && name != Desk.aboutName) Desk.does("rename", name)
    }
    val own = Desk.aboutOwn
    fun gone() {
        keep()
        close()
    }
    BackHandler { gone() }
    TopBar("Calendar", back = ::gone)
    Column(Modifier.weight(1f).verticalScroll(rememberScrollState()).imePadding().navigationBarsPadding().padding(bottom = 30.dp)) {
        Column(Modifier.padding(horizontal = Gap.edge).padding(top = 10.dp), Arrangement.spacedBy(12.dp)) {
            Field(name, { name = it }, hint = "Name") { keep() }
            Text(Desk.aboutKind, color = ink.ink3, style = Type.small)
            if (c.trouble.isNotEmpty()) Trouble(c.trouble)
        }
        Palette(c.tint, modifier = Modifier.padding(horizontal = 9.dp, vertical = 10.dp)) { Desk.does("tint", it) }
        Group {
            if (!c.fixed) Switch("New events go here", value = Desk.aboutUsual) { Desk.does("set_about", "usual", if (it) "yes" else "no") }
            Switch("Reminders", value = Desk.aboutRemind) { Desk.does("set_about", "remind", if (it) "yes" else "no") }
            if (Desk.aboutRemind && !c.fixed) {
                Choice("For new events", Desk.aboutBells, Desk.bellChoices) { Desk.does("set_about", "bells", it) }
                Choice("For new whole days", Desk.aboutDayBells, Desk.dayBellChoices) { Desk.does("set_about", "day-bells", it) }
            }
        }
        Group {
            Setting("Save as a file", icon = R.drawable.ic_download, does = { Desk.does("set_about", "export", "") })
            if (!c.fixed) Setting("Import", icon = R.drawable.ic_upload, does = { Desk.does("set_about", "import", "") })
        }
        val verb = if (own) "Delete" else if (Desk.aboutKind == "Subscribed") "Unsubscribe" else "Don't show it here"
        Box(Modifier.padding(horizontal = 14.dp, vertical = 18.dp)) { Button(verb, kind = Kind.Danger, small = true, caps = false) { sure = true } }
        if (sure) Sure(
            if (own) "Delete ${c.name}?" else if (verb == "Unsubscribe") "Unsubscribe from ${c.name}?" else "Stop showing ${c.name} here?",
            when {
                !own && verb == "Unsubscribe" -> "It leaves this phone. You can subscribe again with its address."
                !own -> "It stays on its server. Settings brings it back."
                Desk.aboutCount == 0 -> "It's empty."
                Desk.aboutCount == 1 -> "The one thing in it goes too" + (twin?.let { ", here and on $it." } ?: ". It's only on this phone.")
                else -> "All ${Desk.aboutCount} in it go too" + (twin?.let { ", here and on $it." } ?: ". They're only on this phone.")
            },
            if (own) "Delete" else if (verb == "Unsubscribe") verb else "Don't show it", { sure = false },
        ) {
            // on the desktop the button is pressed twice
            if (own && Desk.aboutCount > 0) Desk.does("forget_calendar")
            Desk.does("forget_calendar")
        }
    }
}

/** One of several, with what's so now at its right. */
@Composable
internal fun Choice(title: String, now: String, options: List<Option>, about: String = "", does: (String) -> Unit) {
    var open by remember { mutableStateOf(false) }
    Setting(title, now, about = about, does = { open = true }) { Glyph(R.drawable.ic_chevron_down, 16.dp, ink.ink3) }
    if (open) OptionSheet(title, options, { it.label == now }, { open = false }, does)
}

@Composable
internal fun OptionSheet(title: String, options: List<Option>, chosen: (Option) -> Boolean, away: () -> Unit, does: (String) -> Unit) = Sheet(away) { close ->
    SheetTitle(title)
    options.forEach { o -> Line(o.label, note = o.note, chosen = chosen(o)) { close { does(o.key) } } }
}

// ── a file that's brought in ────────────────────────────────────────────────

@Composable
private fun BringPage() = Column(Modifier.fillMaxSize()) {
    TopBar("Import", back = ::close)
    Column(Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(horizontal = 6.dp).navigationBarsPadding(), Arrangement.spacedBy(12.dp)) {
        Column(Modifier.padding(horizontal = 14.dp).padding(top = 12.dp), Arrangement.spacedBy(6.dp)) {
            Text(Desk.bringFile, style = Type.h3)
            Text(Desk.bringWords, color = ink.ink2)
        }
        Group { Choice("Into", Desk.bringToWords, Desk.bringInto) { Desk.does("bring_pick", it) } }
        Row(Modifier.padding(horizontal = 14.dp, vertical = 6.dp), Arrangement.spacedBy(10.dp)) {
            Button("Import", Modifier.weight(1f), caps = false) { Desk.does("bring") }
            Button("Cancel", Modifier.weight(1f), kind = Kind.Line, caps = false, does = ::close)
        }
    }
}

// ── over any page ───────────────────────────────────────────────────────────

@Composable
internal fun Asking() {
    if (Desk.ask.isNotEmpty()) Sheet({ Desk.does("answered", "") }) { close ->
        // the sheet's own way out says no, so an answer goes first
        fun say(k: String) = Desk.does("answered", k).also { close {} }
        SheetTitle(Desk.ask, note = Desk.askWords)
        Column(Modifier.padding(horizontal = Gap.edge).padding(top = 4.dp, bottom = 6.dp), Arrangement.spacedBy(8.dp)) {
            Desk.askAnswers.forEachIndexed { i, a -> Button(a.label, Modifier.fillMaxWidth(), kind = if (i > 0) Kind.Soft else if (Desk.askBad) Kind.Danger else Kind.Paper, caps = false) { say(a.key) } }
            Button("Cancel", Modifier.fillMaxWidth(), kind = Kind.Quiet, caps = false) { close {} }
        }
    }
    if (Desk.menu.isNotEmpty()) Sheet({ Desk.does("menu_close") }) { close ->
        Desk.menu.forEach { o -> Line(o.label, menuIcons[o.key], danger = o.key == "remove") { Desk.does("menu_picked", o.key); close {} } }
    }
}

private val menuIcons = mapOf(
    "open" to R.drawable.ic_calendar_days, "tick" to R.drawable.ic_check, "edit" to R.drawable.ic_pencil, "tomorrow" to R.drawable.ic_sunrise, "week" to R.drawable.ic_skip_forward,
    "again" to R.drawable.ic_layers, "join" to R.drawable.ic_video, "copy" to R.drawable.ic_copy, "file" to R.drawable.ic_share, "remove" to R.drawable.ic_trash_2,
)

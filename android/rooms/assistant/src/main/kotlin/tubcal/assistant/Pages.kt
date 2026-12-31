// The conversation's page, the past ones, its strip over the bar while it goes on
// elsewhere, and its settings.
package tubcal.assistant

import androidx.compose.animation.*
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.coerceAtMost
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import tubcal.R
import tubcal.core.*
import tubcal.ui.*
import tubcal.ui.Trouble

private val answer = Type.reading.copy(fontSize = 17.sp, lineHeight = 26.sp)

/** Why it can't be asked, in words, and what helps. Null: it can. */
private class Not(val title: String, val words: String, val act: String = "", val does: () -> Unit = {})

private fun not(): Not? {
    val w = Talk.way
    val name = w?.name?.ifEmpty { null } ?: "your computer"
    return when {
        w == null || !w.linked -> Not("Link a computer first", "The Assistant runs in Tubcal on your computer. Link this phone to use it from here.", "Link to a computer") { Nav.open("computer") }
        !w.here -> Not("$name is offline", "Open Tubcal on it to use the Assistant.", "Try again") { again(w) }
        !w.may -> Not("Turned off on $name", "Turn on “Use the Assistant” there in Settings → Phone.", "Try again") { again(w) }
        w.state.isEmpty() -> Not("Not installed on $name", "Install the Assistant there in Settings → Modules.", "Try again") { again(w) }
        !w.state.b("ready") -> Not("The Assistant isn't set up yet", w.state.s("trouble").ifEmpty { "Open the Assistant once on $name." }, "Try again") { again(w) }
        else -> null
    }
}

private fun again(w: tubcal.core.Line) {
    Core.scope.launch { w.look() }
}

private fun state(): String = when {
    Talk.doing.isNotEmpty() -> Talk.doing
    Talk.mode == Mode.Listening || Talk.mode == Mode.Hearing -> "Listening"
    Talk.mode == Mode.Thinking -> if (Talk.live.isEmpty()) "Thinking" else ""
    else -> ""
}

/** What the ring does when it's pressed, for a screen reader. */
private fun ring(): String = when {
    Talk.mode == Mode.Speaking || Talk.mode == Mode.Thinking -> "Stop"
    Talk.aloud -> "End the conversation"
    else -> "Talk to the Assistant"
}

// ── the conversation ────────────────────────────────────────────────────────

@Composable
internal fun TalkPage(e: Entry) {
    val w = Talk.way
    val not = not()
    LaunchedEffect(w?.here, w?.may, Core.shown, not == null) { if (Core.shown && not == null) Talk.open() }
    // it's asked again now and then, while the page waits for it
    LaunchedEffect(not == null, Core.shown) {
        while (not != null && Core.shown) {
            delay(12_000)
            if (w?.here == true) w.look()
        }
    }
    Column(Modifier.fillMaxSize().imePadding()) {
        Head()
        AnimatedContent(Talk.empty, Modifier.weight(1f).fillMaxWidth(), { fadeIn(tween(260, 90)) togetherWith fadeOut(tween(120)) }, label = "talk") { empty ->
            if (empty) Rest(not) else Lines(e)
        }
        if (not == null || !Talk.empty) Foot(not == null)
    }
}

@Composable
private fun Head() = Row(Modifier.statusBarsPadding().fillMaxWidth().height(58.dp).padding(start = Gap.edge, end = 6.dp), Arrangement.spacedBy(2.dp), Alignment.CenterVertically) {
    Column(Modifier.weight(1f)) {
        if (Talk.empty) Title("Assistant", Type.h3, lines = 1)
        else Title(Talk.title.ifEmpty { "New conversation" }, Type.strong, lines = 1)
        if (Prefs.private) Text("Private session: nothing is saved", color = ink.ink3, style = Type.tiny)
        else Talk.way?.name?.takeIf { it.isNotEmpty() && Talk.open }?.let { Text("On $it", color = ink.ink3, style = Type.tiny, maxLines = 1, overflow = TextOverflow.Ellipsis) }
    }
    if (Talk.open) RoundButton(R.drawable.ic_history, "Past conversations") { Nav.open("assistant-past") }
    if (!Talk.empty) RoundButton(R.drawable.ic_square_pen, "New conversation") { Talk.fresh() }
}

/** Nothing said yet: the ring, large, with the time of day in it. */
@Composable
private fun Rest(not: Not?) = BoxWithConstraints(Modifier.fillMaxSize()) {
    val high = maxHeight
    val more = not != null || (Talk.tries.isNotEmpty() && !Talk.aloud)
    // with the keyboard up there's less room: the ring gives way
    val area = (high - if (more) 236.dp else 84.dp).coerceAtMost(372.dp)
    val round = (area * 0.285f).coerceAtMost(98.dp)
    Column(Modifier.fillMaxSize(), Arrangement.Center, Alignment.CenterHorizontally) {
        if (round > 34.dp) Box(Modifier.fillMaxWidth().height(area), Alignment.Center) {
            Ring(round, Talk.mode, Modifier.fillMaxSize().graphicsLayer { alpha = if (not == null) 1f else 0.4f }) { Aloud.eye.look }
            val can = not == null
            Box(Modifier.size(round * 2.3f).press(CircleShape, can, does = Talk::press).semantics { contentDescription = ring() }, Alignment.Center) {
                if (!Talk.aloud && can) Text("Good ${partOfDay()}.", Modifier.width(round * 1.7f), ink.ink, style = if (round > 80.dp) Type.h3 else Type.body, textAlign = TextAlign.Center)
            }
        }
        Column(Modifier.fillMaxWidth().padding(horizontal = 32.dp), Arrangement.spacedBy(8.dp), Alignment.CenterHorizontally) {
            if (not != null) {
                Title(not.title, Type.h3, align = TextAlign.Center)
                Text(not.words, color = ink.ink2, style = Type.small, textAlign = TextAlign.Center)
                if (not.act.isNotEmpty()) Button(not.act, Modifier.padding(top = 10.dp), kind = Kind.Line, small = true, does = not.does)
            } else {
                Text(
                    when {
                        Talk.heard.isNotEmpty() -> Talk.heard
                        Talk.aloud -> state()
                        Talk.way?.state?.b("hears") == true -> "Tap the ring to talk, or type"
                        else -> "Type a question"
                    },
                    Modifier.semantics { liveRegion = LiveRegionMode.Polite }, if (Talk.heard.isNotEmpty()) ink.ink else ink.ink3, style = if (Talk.heard.isNotEmpty()) Type.body else Type.small, textAlign = TextAlign.Center, maxLines = 4,
                )
                if (!Talk.aloud) Column(Modifier.padding(top = 14.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                    Talk.tries.forEach { t -> Text(t, Modifier.press(RoundedCornerShape(Round.m)) { Talk.ask(t) }.padding(horizontal = 16.dp, vertical = 12.dp), ink.ink2, style = Type.title.copy(fontSize = 16.sp), textAlign = TextAlign.Center) }
                }
            }
        }
    }
}

private fun partOfDay(): String = when (java.time.LocalTime.now().hour) {
    in 5..11 -> "morning"
    in 12..17 -> "afternoon"
    else -> "evening"
}

@Composable
private fun Lines(e: Entry) {
    val list = rememberLazyListState()
    Again(e) { list.animateScrollToItem(0) }
    // something said here is always looked at, and so is what came while the page was away
    LaunchedEffect(Talk.turns) { list.scrollToItem(0) }
    var held by remember { mutableStateOf<Said?>(null) }
    val last = Talk.lines.lastOrNull { it.who == "it" }
    LazyColumn(Modifier.fillMaxSize(), list, PaddingValues(start = Gap.edge, end = Gap.edge, top = 4.dp, bottom = 18.dp), reverseLayout = true, verticalArrangement = Arrangement.Top) {
        // from the last to the first
        item("foot") {
            Column(Modifier.fillMaxWidth()) {
                if (Talk.live.isNotEmpty()) MarkedText(Talk.live, answer, Modifier.padding(top = 10.dp))
                val s = state()
                if (s.isNotEmpty() && !Talk.aloud) Breathing(s, Modifier.padding(top = 16.dp).semantics { liveRegion = LiveRegionMode.Polite })
                Talk.waits?.let { Card(it) }
                if (Talk.trouble.isNotEmpty()) Trouble(Talk.trouble, Modifier.padding(top = 16.dp), if (Talk.asked.isNotEmpty()) "Try again" else "Close") { if (Talk.asked.isNotEmpty()) Talk.again() else Talk.trouble = "" }
                Spacer(Modifier.height(1.dp))
            }
        }
        if (Talk.asked.isNotEmpty()) item("asked") { Mine(Talk.asked, Talk.lines.isNotEmpty()) }
        items(Talk.lines.asReversed(), { it.key }, { it.who }) { l ->
            when (l.who) {
                "you" -> Mine(l.plain, l.key != Talk.lines.first().key)
                "note" -> Row(Modifier.fillMaxWidth().padding(top = 14.dp), Arrangement.spacedBy(9.dp), Alignment.CenterVertically) {
                    Glyph(if (l.plain.startsWith("Not ")) R.drawable.ic_x else R.drawable.ic_check, 14.dp, ink.ink3)
                    Text(l.plain, color = ink.ink3, style = Type.small)
                }
                else -> Its(l, l === last && !Talk.busy) { held = l }
            }
        }
    }
    held?.let { l ->
        Sheet({ held = null }) { close ->
            Line("Copy", R.drawable.ic_copy) { close { Window.copy(l.plain) } }
            Line("Share", R.drawable.ic_external_link) { close { Window.share(l.plain) } }
        }
    }
}

@Composable
private fun Mine(words: String, ruled: Boolean) = Column(Modifier.fillMaxWidth()) {
    if (ruled) Rule(Modifier.padding(top = 24.dp))
    Text(words, Modifier.padding(top = 18.dp), ink.ink2, style = Type.body)
}

@Composable
private fun Its(l: Said, last: Boolean, hold: () -> Unit) = Column(
    // beside the last one there are buttons; the others are held
    Modifier.fillMaxWidth().pointerInput(l.key) { detectTapGestures(onLongPress = { hold() }) }.semantics { customActions = listOf(CustomAccessibilityAction("Copy or share") { hold(); true }) },
) {
    MarkedText(l.words, answer, Modifier.padding(top = 10.dp))
    if (l.slips.isNotEmpty()) Column(Modifier.padding(top = 10.dp).fillMaxWidth()) { l.slips.forEach { Opened(it) } }
    if (last) Row(Modifier.offset(x = (-12).dp).padding(top = 2.dp)) {
        RoundButton(R.drawable.ic_copy, "Copy", size = 42.dp, glyph = 16.dp, tint = ink.ink3) { Window.copy(l.plain) }
        RoundButton(R.drawable.ic_external_link, "Share", size = 42.dp, glyph = 16.dp, tint = ink.ink3) { Window.share(l.plain) }
    }
}

/** Something it looked at. */
@Composable
private fun Opened(s: Ref) = Row(
    Modifier.fillMaxWidth().heightIn(min = 46.dp).press(RoundedCornerShape(Round.m), label = "Open") { Talk.tell("slip" to s.n) }.padding(vertical = 7.dp),
    Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
) {
    Glyph(Catalogue.of(s.room)?.icon ?: R.drawable.ic_bookmark, 17.dp, ink.ink3)
    Column(Modifier.weight(1f)) {
        Text(s.title, color = ink.ink, style = Type.small, maxLines = 1, overflow = TextOverflow.Ellipsis)
        if (s.note.isNotEmpty()) Text(s.note, color = ink.ink3, style = Type.tiny, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
    Glyph(R.drawable.ic_chevron_right, 15.dp, ink.ink4)
}

/** What waits for your yes. */
@Composable
private fun Card(w: Waits) = Slip(Modifier.fillMaxWidth().padding(top = 18.dp)) {
    if (w.kind == "plan") return@Slip Planned(w)
    val search = w.kind == "search"
    Column(verticalArrangement = Arrangement.spacedBy(11.dp)) {
        Row(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
            Glyph(Catalogue.of(w.room)?.icon ?: R.drawable.ic_search, 16.dp, ink.ink3)
            Text(if (search) "Search ${w.what} for this?" else "${w.what} to ${w.to}", color = ink.ink2, style = Type.small)
        }
        if (w.subject.isNotEmpty()) Text(w.subject, style = Type.strong)
        Text(w.words, style = answer.copy(fontSize = 16.sp, lineHeight = 24.sp))
        if (search) Text("This conversation includes private information, so web searches need your approval.", color = ink.ink3, style = Type.small)
        FlowRow(Modifier.padding(top = 4.dp), Arrangement.spacedBy(8.dp), Arrangement.spacedBy(8.dp)) {
            Button(if (search) "Search" else "Send", small = true, busy = Talk.sending) { Talk.yes() }
            if (!search) Button("Edit", kind = Kind.Line, small = true, on = !Talk.sending) { Talk.change() }
            Button(if (search) "Don't search" else "Don't send", kind = Kind.Line, small = true, on = !Talk.sending) { Talk.no() }
        }
    }
}

/** Something for the calendar on the computer: what, when, and what speaks against it. */
@Composable
private fun Planned(w: Waits) = Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
    Row(Modifier.padding(bottom = 4.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
        Glyph(R.drawable.ic_calendar_days, 16.dp, ink.ink3)
        Text(w.what, color = ink.ink2, style = Type.small)
    }
    Text(w.subject, style = answer)
    if (w.words.isNotEmpty()) Text(w.words, style = Type.body)
    if (w.was.isNotEmpty()) Text("Before: ${w.was}", color = ink.ink3, style = Type.small)
    if (w.more.isNotEmpty()) Text(w.more, color = ink.ink3, style = Type.small)
    if (w.warn.isNotEmpty()) Row(Modifier.padding(top = 4.dp), Arrangement.spacedBy(9.dp)) {
        Glyph(R.drawable.ic_triangle_alert, 16.dp, ink.shu, Modifier.padding(top = 2.dp))
        Text(w.warn, color = ink.ink2, style = Type.small)
    }
    FlowRow(Modifier.padding(top = 9.dp), Arrangement.spacedBy(8.dp), Arrangement.spacedBy(8.dp)) {
        Button(w.yes.ifEmpty { "Yes" }, small = true) { Talk.yes() }
        Button("Cancel", kind = Kind.Line, small = true) { Talk.no() }
    }
}

// ── the foot ────────────────────────────────────────────────────────────────

@Composable
private fun Foot(can: Boolean) {
    var words by rememberSaveable { mutableStateOf("") }
    var write by remember { mutableStateOf(false) }
    AnimatedContent(Talk.aloud, Modifier.fillMaxWidth(), { fadeIn(tween(220, 60)) togetherWith fadeOut(tween(90)) }, label = "foot") { aloud ->
        if (aloud) Speaking { write = true; Talk.end() }
        else Column(Modifier.fillMaxWidth().padding(start = 14.dp, end = 10.dp, top = 6.dp, bottom = 10.dp), Arrangement.spacedBy(8.dp)) {
            // in a conversation it's told among the lines
            if (Talk.empty && Talk.trouble.isNotEmpty()) Trouble(Talk.trouble, Modifier.padding(end = 4.dp), "Close") { Talk.trouble = "" }
            Row(verticalAlignment = Alignment.Bottom, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                val keys = LocalSoftwareKeyboardController.current
                fun send() {
                    if (words.isBlank() || !can) return
                    keys?.hide()
                    Talk.ask(words)
                    words = ""
                }
                Field(words, { words = it }, Modifier.weight(1f), if (Talk.waits != null) "Yes, no, or what to change" else "Ask a question", lines = 5, action = ImeAction.Send, round = true, grows = true, open = write, done = ::send)
                when {
                    words.isNotBlank() -> RoundButton(R.drawable.ic_send_horizontal, "Ask", size = 48.dp, kind = Kind.Paper, on = can) { send() }
                    Talk.busy -> RoundButton(R.drawable.ic_square_stop, "Stop", size = 48.dp) { Talk.stop() }
                    !Talk.empty && Talk.way?.state?.b("hears") == true -> Box(Modifier.size(48.dp).press(CircleShape, can) { Talk.press() }.semantics { contentDescription = ring() }, Alignment.Center) {
                        Ring(14.dp, Talk.mode, Modifier.fillMaxSize()) { Aloud.eye.look }
                    }
                }
            }
        }
    }
}

/** A conversation aloud: the ring, what it hears, and the ways out of it. */
@Composable
private fun Speaking(write: () -> Unit) = Column(Modifier.fillMaxWidth().padding(bottom = 10.dp), horizontalAlignment = Alignment.CenterHorizontally) {
    // before anything's said, the large ring is on the page
    val small = !Talk.empty
    if (small) {
        Rule(Modifier.padding(horizontal = Gap.edge))
        Text(
            Talk.heard.ifEmpty { state() }, Modifier.fillMaxWidth().padding(horizontal = 34.dp).padding(top = 12.dp).heightIn(min = 22.dp).semantics { liveRegion = LiveRegionMode.Polite },
            if (Talk.heard.isEmpty()) ink.ink3 else ink.ink, style = Type.small, textAlign = TextAlign.Center, maxLines = 2, overflow = TextOverflow.Ellipsis,
        )
    }
    Box(Modifier.fillMaxWidth().height(if (small) 176.dp else 60.dp), Alignment.Center) {
        if (small) {
            Ring(52.dp, Talk.mode, Modifier.fillMaxSize()) { Aloud.eye.look }
            Box(Modifier.size(128.dp).press(CircleShape, does = Talk::press).semantics { contentDescription = ring() })
        }
        Row(Modifier.fillMaxWidth().padding(horizontal = 26.dp), Arrangement.SpaceBetween) {
            RoundButton(R.drawable.ic_keyboard, "Type instead", size = 52.dp, kind = Kind.Soft, does = write)
            RoundButton(R.drawable.ic_x, "End the conversation", size = 52.dp, kind = Kind.Soft) { Talk.end() }
        }
    }
}

// ── elsewhere ───────────────────────────────────────────────────────────────

/** Over the bar, in the other rooms: it goes on talking, or has just opened something. */
@Composable
internal fun StripLine() {
    Column(Modifier.fillMaxWidth().background(ink.panel)) {
        Rule()
        Row(Modifier.fillMaxWidth().height(62.dp).press(label = "Open the Assistant") { Talk.strip(true) }, verticalAlignment = Alignment.CenterVertically) {
            Box(Modifier.padding(start = 6.dp).size(54.dp), Alignment.Center) { Ring(16.dp, Talk.mode, Modifier.fillMaxSize()) { Aloud.eye.look } }
            Box(Modifier.weight(1f).padding(horizontal = 8.dp)) {
                val s = state()
                val last = Talk.lines.lastOrNull()?.takeIf { it.who != "you" }
                when {
                    Talk.heard.isNotEmpty() -> Text(Talk.heard, color = ink.ink, style = Type.small, maxLines = 2, overflow = TextOverflow.Ellipsis)
                    Talk.live.isNotEmpty() -> MarkedText(Talk.live, Type.small, color = ink.ink2, lines = 2)
                    s.isNotEmpty() -> Text(s, color = ink.ink3, style = Type.small, maxLines = 2)
                    last != null -> Text(last.plain, color = ink.ink2, style = Type.small, maxLines = 2, overflow = TextOverflow.Ellipsis)
                }
            }
            RoundButton(R.drawable.ic_x, if (Talk.aloud) "End the conversation" else "Close", glyph = 18.dp) { Talk.strip(false) }
            Spacer(Modifier.width(6.dp))
        }
    }
}

// ── past conversations ──────────────────────────────────────────────────────

@Composable
internal fun PastPage() {
    var words by rememberSaveable { mutableStateOf("") }
    var held by remember { mutableStateOf<Past?>(null) }
    LaunchedEffect(words) {
        if (words.isNotEmpty()) delay(300)
        Talk.look(words)
    }
    val all = Talk.past
    Page("Past conversations") {
        LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 40.dp)) {
            item("search") { Search(words, { words = it }, "Search conversations", Modifier.fillMaxWidth().padding(horizontal = Gap.edge).padding(top = 14.dp, bottom = 8.dp)) }
            when {
                all == null -> item("wait") { Breathing("", Modifier.padding(horizontal = Gap.edge, vertical = 24.dp)) }
                all.isEmpty() -> item("none") {
                    if (words.isEmpty()) Empty("No conversations yet", "They're saved on ${Talk.way?.name ?: "the computer"}, not on this phone.", R.drawable.ic_history)
                    else Empty("Nothing found", "No conversation has “$words” in it.", R.drawable.ic_search)
                }
                else -> all.groupBy { it.day }.forEach { (day, some) ->
                    item("d$day") { Kicker(day, Modifier.padding(horizontal = Gap.edge).padding(top = 20.dp, bottom = 6.dp)) }
                    items(some, { it.id }) { p ->
                        Line(p.title.ifEmpty { "A conversation" }, note = Fmt.clock(p.at), chosen = p.id == Talk.id, long = { held = p }) {
                            Nav.back()
                            Talk.go(p)
                        }
                    }
                }
            }
        }
    }
    held?.let { p ->
        Sheet({ held = null }) { close ->
            SheetTitle(p.title.ifEmpty { "A conversation" }, note = Fmt.date(p.at))
            Line("Delete", R.drawable.ic_trash_2, "Also from the computer", danger = true) { close { Talk.drop(p) } }
        }
    }
}

// ── settings ────────────────────────────────────────────────────────────────

@Composable
internal fun Settled() = Column {
    var sure by remember { mutableStateOf(false) }
    val w = Talk.way
    val not = not()
    if (not != null) Group {
        Setting(not.title, not.words, does = if (w?.linked == true) null else ({ Nav.open("computer") })) { if (w?.linked != true) Glyph(R.drawable.ic_chevron_right, 16.dp, ink.ink4) }
    }
    Group("Voice") {
        Switch("Read answers to typed questions aloud", value = Set.aloud) { Set.aloud = it }
        if (Aloud.over) Switch("Let me interrupt", value = Set.over, about = "It stops and listens when you start talking. If the speaker is loud, it may hear itself.") { Set.over = it }
        Setting("Microphone", "Only used while you talk to the Assistant. Sound goes to your computer over the encrypted link and isn't saved.")
    }
    if (w != null && w.linked && w.state.isNotEmpty()) Group("On ${w.name}") {
        Setting("Model", w.state.s("mind").ifEmpty { "None chosen yet" })
        Setting("Voice", if (w.state.b("hears")) "Installed" else "Not installed. Add it on the computer in Settings → Assistant.")
        Setting("Rooms it can search", "Chosen on the computer")
    }
    if (not == null) Group("Conversations") {
        Setting("Past conversations", "Saved on the computer, not on this phone", does = { Nav.open("assistant-past") }) { Glyph(R.drawable.ic_chevron_right, 16.dp, ink.ink4) }
        Setting("Delete all", does = { sure = true })
    }
    if (sure) Sure("Delete all conversations?", "This includes the ones you had on the computer. It can't be undone.", "Delete all", { sure = false }) { Talk.clear() }
}

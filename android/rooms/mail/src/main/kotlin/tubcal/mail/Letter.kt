package tubcal.mail

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import java.io.File
import kotlinx.coroutines.launch
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonObject
import tubcal.R
import tubcal.core.*
import tubcal.core.Entry
import tubcal.ui.*
import tubcal.ui.Trouble

@Serializable
data class LetterLine(
    val id: Long, val who: String = "", val address: String = "", val initial: String = "", val tint: Int = 0, val to: String = "", @SerialName("when") val time: String = "", val long: String = "", val snippet: String = "",
    val unread: Boolean = false, val starred: Boolean = false, val mine: Boolean = false, val draft: Boolean = false, val folder: String = "", val open: Boolean = false,
)

@Serializable
data class JsonPlace(val path: String, val label: String, val role: String = "")

@Serializable
data class Conv(
    val account: String, val thread: String, val subject: String = "", val people: String = "", val of: String = "", val letters: List<LetterLine> = emptyList(), val starred: Boolean = false, val unread: Boolean = false,
    val snoozed: String = "", val leave: String = "", val pile: Int = -1, val places: List<JsonPlace> = emptyList(), val bin: Boolean = false, val junk: Boolean = false, val inbox: Boolean = false,
)

@Serializable
data class FileLine(val part: Int, val name: String = "", val size: String = "", val kind: String = "", val mime: String = "", val picture: String = "")

@Serializable
data class Invite(
    val title: String = "", @SerialName("when") val time: String = "", val at: Long = 0, val place: String = "",
    /** The file itself, whom it was sent to and who wrote it: for the Calendar. */
    val ics: String = "", val me: List<String> = emptyList(), val from: String = "",
)

/** What the Calendar says of an invitation (desktop's core/src/agenda.rs). */
@Serializable
private data class Card(
    val head: String = "", val title: String = "", @SerialName("when") val time: String = "", val place: String = "", val day: String = "", val clash: Boolean = false,
    val there: String = "", val answer: String = "", val asks: Boolean = false, val act: String = "", val note: String = "",
)

@Serializable
data class Body(
    val blocks: List<JsonObject> = emptyList(), val earlier: List<JsonObject> = emptyList(), val signature: String = "", val held: Int = 0, val files: List<FileLine> = emptyList(), val invite: Invite? = null,
    val coming: Boolean = false, val trouble: String = "",
    // a mail on its way out has these
    val subject: String = "", val state: String = "", val bad: Boolean = false, val who: String = "", val address: String = "", val initial: String = "", val tint: Int = 0, val to: String = "",
)

/** One conversation, open: what's unfolded in it, and the words that came. */
internal class Reading(val account: String, val thread: String) {
    var conv by mutableStateOf<Conv?>(null)
    var trouble by mutableStateOf<String?>(null)
    val open = mutableStateMapOf<Long, Boolean>()
    val more = mutableStateMapOf<String, Boolean>()
    val bodies = mutableStateMapOf<Long, Body>()
    private val pictures = mutableSetOf<Long>()
    private var seen = false

    fun isOpen(l: LetterLine) = open[l.id] ?: l.open

    suspend fun load() {
        val c = try {
            Lib.ask("conv", "account" to account, "thread" to thread, "box" to Desk.box, "query" to "").to<Conv>()
        } catch (e: tubcal.core.Trouble) {
            if (conv == null) trouble = e.message
            return
        }
        // what was unfolded as it opened stays so once it's read
        if (conv == null) c.letters.forEach { if (it.open) open[it.id] = true }
        conv = c
        c.letters.filter { isOpen(it) && bodies[it.id]?.coming != false }.forEach { body(it.id) }
        if (!seen && Set.read) {
            seen = true
            val new = c.letters.filter { it.unread && isOpen(it) }.map { it.id }
            if (new.isNotEmpty()) Lib.ask("read", "ids" to new, "on" to true)
            Notices.gone("mail:$account\u001f$thread")
        }
    }

    suspend fun body(id: Long, all: Boolean = false) {
        if (all) pictures += id
        bodies[id] = try {
            Lib.ask("letter", "id" to id, "pictures" to (id in pictures)).to<Body>()
        } catch (e: tubcal.core.Trouble) {
            Body(trouble = e.message ?: "")
        }
    }

    fun turn(l: LetterLine) {
        val on = !isOpen(l)
        open[l.id] = on
        if (on) Core.scope.launch {
            if (bodies[l.id] == null) body(l.id)
            if (l.unread && Set.read) Lib.ask("read", "ids" to listOf(l.id), "on" to true)
        }
    }
}

@Composable
fun Conversation(e: Entry) {
    val account = e.arg.substringBefore('\u001f')
    val thread = e.arg.substringAfter('\u001f')
    val r = e.keep("reading") { Reading(account, thread) }
    LaunchedEffect(Desk.turn) { r.load() }
    val state = rememberLazyListState()
    val c = r.conv
    var more by remember { mutableStateOf(false) }
    r.trouble?.let { t ->
        return Column {
            TopBar("")
            Empty("This mail is no longer here", t, R.drawable.ic_mail)
        }
    }
    val row = Row(account = account, thread = thread, who = c?.letters?.firstOrNull { !it.mine }?.who ?: "", starred = c?.starred == true)

    // gone from here: the next one in the list, or the list
    fun on() {
        val among = Desk.among
        val i = among.indexOfFirst { it.account == account && it.thread == thread }
        val next = if (Set.after == "next" && i >= 0) among.drop(i + 1).firstOrNull { it.kind == "conv" && it.draft == 0L } else null
        if (Nav.top.id != e.id) return
        if (next != null) Nav.replace("mail-conv:${next.account}\u001f${next.thread}") else Nav.back()
    }

    Column(Modifier.fillMaxSize()) {
        TopBar(c?.subject ?: "", scrolled(state, 40.dp, 70.dp)) {
            if (c != null) {
                if (c.bin || c.junk) RoundButton(R.drawable.ic_inbox, "Move to inbox") { Desk.act("inbox", listOf(row), then = ::on) }
                else RoundButton(R.drawable.ic_archive, "Archive", on = c.inbox || Desk.box != "archive") { Desk.act("archive", listOf(row), then = ::on) }
                if (!c.bin) RoundButton(R.drawable.ic_trash_2, "Move to bin") { Desk.act("trash", listOf(row), then = ::on) }
                RoundButton(R.drawable.ic_mail, "Mark as unread") {
                    Desk.act("unread", listOf(row))
                    Nav.back()
                }
                RoundButton(R.drawable.ic_ellipsis, "More") { more = true }
            }
        }
        Box(Modifier.weight(1f)) {
            Flow(e, state = state, pad = PaddingValues(bottom = 100.dp)) {
                item("head") {
                    Column(Modifier.padding(horizontal = Gap.edge).padding(top = 6.dp, bottom = 14.dp), Arrangement.spacedBy(8.dp)) {
                        if (c == null) {
                            Ghost(Modifier.fillMaxWidth(0.9f).height(26.dp))
                            Ghost(Modifier.fillMaxWidth(0.5f).height(26.dp))
                        } else {
                            Title(c.subject, Type.name, lines = 6)
                            Facts(c.of, if (c.letters.size > 1) "${c.letters.size} mails" else "", if (c.letters.size > 2) c.people else "", lines = 2)
                            if (c.snoozed.isNotEmpty()) Pill(c.snoozed, tint = ink.mist, fill = ink.mistSoft)
                        }
                    }
                }
                c?.letters?.forEachIndexed { i, l -> letter(r, l, i == c.letters.lastIndex, c.letters.size == 1) }
                if (c != null && c.leave.isNotEmpty()) item("leave") { Leave(c) }
            }
            if (c != null && c.letters.isNotEmpty()) Answers(c, Modifier.align(Alignment.BottomCenter))
        }
    }
    if (more && c != null) MoreSheet(listOf(row), !c.starred, c.pile.takeIf { it >= 0 }, c.places, "", ::on, extra = { close ->
        val last = c.letters.last()
        if (c.leave.isNotEmpty()) Line("Unsubscribe", R.drawable.ic_mail_x, "From ${c.leave}") { close { leave(c) } }
        Line("View source", R.drawable.ic_code) { close { Nav.open("mail-source:${last.id}") } }
    }) { more = false }
}

private fun leave(c: Conv): Unit = Core.scope.launch {
    val v = Lib.ask("leave", "account" to c.account, "thread" to c.thread)
    if (v.s("page").isNotEmpty()) Window.web(v.s("page")) else Say.it(v.s("said"))
}.let {}

@Composable
private fun Leave(c: Conv) {
    var sure by remember { mutableStateOf(false) }
    Row(Modifier.padding(horizontal = Gap.edge, vertical = 18.dp)) { Button("Unsubscribe", icon = R.drawable.ic_mail_x, kind = Kind.Line, small = true) { sure = true } }
    if (sure) Sure("Unsubscribe?", "Tubcal asks ${c.leave} to remove you, using the method given in the mail.", "Unsubscribe", { sure = false }, danger = false) { leave(c) }
}

/** At the foot, where the thumb is. */
@Composable
private fun Answers(c: Conv, modifier: Modifier) {
    Window.Foot(72.dp)
    val last = c.letters.lastOrNull { !it.draft } ?: c.letters.last()
    val draft = c.letters.lastOrNull { it.draft }
    // more than one other person was in on it
    val others = last.to.contains(',') || last.to.contains(" and ")
    Row(
        modifier.fillMaxWidth().background(androidx.compose.ui.graphics.Brush.verticalGradient(0f to ink.bg.copy(alpha = 0f), 0.45f to ink.bg)).padding(horizontal = Gap.edge).padding(top = 26.dp, bottom = 14.dp),
        Arrangement.spacedBy(10.dp), Alignment.CenterVertically,
    ) {
        if (draft != null) Button("Continue draft", Modifier.weight(1f), R.drawable.ic_file_pen) { Nav.open("mail-write:row ${draft.id}") }
        else {
            Button("Reply", Modifier.weight(1f), R.drawable.ic_reply) { Nav.open("mail-write:reply ${last.id}") }
            if (others) RoundButton(R.drawable.ic_reply_all, "Reply to all", size = 50.dp, kind = Kind.Line) { Nav.open("mail-write:all ${last.id}") }
            RoundButton(R.drawable.ic_forward, "Forward", size = 50.dp, kind = Kind.Line) { Nav.open("mail-write:forward ${last.id}") }
        }
    }
}

// ── a letter ────────────────────────────────────────────────────────────────

private fun LazyListScope.letter(r: Reading, l: LetterLine, last: Boolean, single: Boolean) {
    val open = r.isOpen(l)
    item("l${l.id}") { LetterHead(r, l, open, single) }
    if (open) words("${l.id}", r.bodies[l.id], l.id, r)
    item("e${l.id}") { if (!last) Rule(Modifier.padding(horizontal = Gap.edge).padding(top = if (open) 20.dp else 0.dp)) }
}

/** What a mail says, piece by piece: a long one is only drawn where you are in it. */
private fun LazyListScope.words(key: String, b: Body?, id: Long, r: Reading?) {
    if (b == null || b.coming) return item("w$key") { Box(Modifier.fillMaxWidth().padding(vertical = 40.dp), Alignment.Center) { Breathing("Loading the mail") } }
    if (b.trouble.isNotEmpty()) return item("t$key") { Trouble(b.trouble, Modifier.padding(horizontal = Gap.edge, vertical = 10.dp)) { r?.let { Core.scope.launch { it.body(id) } } } }
    if (b.held > 0 && r != null) item("h$key") { HeldBack(b.held, r, id) }
    b.invite?.let { v -> item("i$key") { Invited(v) } }
    itemsIndexed(b.blocks, { i, _ -> "b$key $i" }) { _, x -> Piece(x) }
    if (b.files.isNotEmpty()) item("f$key") { FilesRow(id, b.files) }
    if (b.signature.isNotBlank()) item("s$key") {
        Folded("Signature", r?.more?.get("s$key") == true, { on -> r?.more?.set("s$key", on) }) { Text(b.signature, Modifier.padding(horizontal = Gap.edge, vertical = 4.dp), ink.ink3, style = Type.small) }
    }
    if (b.earlier.isNotEmpty()) {
        val on = r?.more?.get("q$key") == true
        item("q$key") { Folded("Quoted text", on, { r?.more?.set("q$key", it) }) {} }
        if (on) itemsIndexed(b.earlier, { i, _ -> "o$key $i" }) { _, x -> Box(Modifier.graphicsLayer { alpha = 0.72f }) { Piece(x) } }
    }
}

@Composable
internal fun Piece(b: JsonObject) {
    if (b.s("k") == "Held") Row(
        Modifier.padding(horizontal = Gap.edge, vertical = 6.dp).fillMaxWidth().background(ink.sunken, RoundedCornerShape(Round.m)).padding(horizontal = 14.dp, vertical = 11.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically,
    ) {
        Glyph(R.drawable.ic_image_off, 15.dp, ink.ink4)
        Text(b.s("caption").ifEmpty { "Picture not loaded" }, color = ink.ink3, style = Type.small, maxLines = 1, overflow = TextOverflow.Ellipsis)
    } else if (b.s("k") == "Picture") BlockView(b, Set.scale, serif = false) else SelectionContainer { BlockView(b, Set.scale, serif = false) }
}

@Composable
private fun LetterHead(r: Reading, l: LetterLine, open: Boolean, single: Boolean) {
    var facts by remember { mutableStateOf(false) }
    Row(
        Modifier.fillMaxWidth().then(if (single) Modifier else Modifier.press(label = if (open) "Collapse" else "Expand") { r.turn(l) }).padding(horizontal = Gap.edge, vertical = if (open) 14.dp else 12.dp),
        Arrangement.spacedBy(13.dp), if (open) Alignment.Top else Alignment.CenterVertically,
    ) {
        Mark(l.initial, l.tint, if (open) 40.dp else 32.dp, faint = !open && !l.unread)
        Column(Modifier.weight(1f), Arrangement.spacedBy(1.dp)) {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(l.who, Modifier.weight(1f, fill = false), style = Type.body.copy(fontWeight = if (l.unread || open) FontWeight.W700 else FontWeight.W500), maxLines = 1, overflow = TextOverflow.Ellipsis)
                if (l.draft) Pill("Draft")
                if (l.folder.isNotEmpty()) Pill(l.folder, tint = ink.ink3, fill = ink.sunken)
            }
            if (open) Row(Modifier.press(RoundedCornerShape(Round.s), label = "Show sender and recipients") { facts = true }.padding(vertical = 2.dp), Arrangement.spacedBy(4.dp), Alignment.CenterVertically) {
                Text(l.to.ifEmpty { l.address }, Modifier.weight(1f, fill = false), ink.ink3, style = Type.small, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Glyph(R.drawable.ic_chevron_down, 13.dp, ink.ink4)
            } else Text(l.snippet, color = ink.ink3, style = Type.small, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        Column(horizontalAlignment = Alignment.End, verticalArrangement = Arrangement.spacedBy(5.dp)) {
            Text(l.time, color = ink.ink3, style = Type.tiny)
            if (l.starred) Glyph(R.drawable.ic_star_fill, 13.dp, ink.gold, label = "Starred")
        }
    }
    if (facts) FactsSheet(l) { facts = false }
}

/** Who wrote it, to whom, and what can be done with this one mail. */
@Composable
private fun FactsSheet(l: LetterLine, away: () -> Unit) = Sheet(away) { close ->
    val lines by produceState(emptyList<Pair<String, String>>()) { value = facts(Lib.ask("letter", "id" to l.id, "pictures" to false).s("details")) }
    SheetTitle(l.who, l.long, l.address)
    SelectionContainer {
        Column(Modifier.padding(horizontal = Gap.edge).padding(bottom = 10.dp), Arrangement.spacedBy(9.dp)) {
            lines.forEach { (k, v) ->
                Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    Text(k, Modifier.width(72.dp), ink.ink3, style = Type.small)
                    Text(v, Modifier.weight(1f), style = Type.small)
                }
            }
        }
    }
    Line("Reply", R.drawable.ic_reply) { close { Nav.open("mail-write:reply ${l.id}") } }
    Line("Forward", R.drawable.ic_forward) { close { Nav.open("mail-write:forward ${l.id}") } }
    if (!l.mine) Line("Write to ${l.who}", R.drawable.ic_square_pen) { close { Desk.write(l.address) } }
    Line("Copy the address", R.drawable.ic_copy) { close { Window.copy(l.address) } }
    Line("View source", R.drawable.ic_code) { close { Nav.open("mail-source:${l.id}") } }
}

/** "To: Anna <anna@…>", line by line. */
private fun facts(v: String) = v.lines().filter { it.isNotBlank() }.map { it.substringBefore(": ") to it.substringAfter(": ") }

@Composable
private fun HeldBack(n: Int, r: Reading, id: Long) {
    val shape = RoundedCornerShape(Round.m)
    val from = r.conv?.letters?.find { it.id == id }
    Column(Modifier.padding(horizontal = Gap.edge, vertical = 8.dp).fillMaxWidth().background(ink.mistSoft, shape).padding(14.dp), Arrangement.spacedBy(10.dp)) {
        Row(horizontalArrangement = Arrangement.spacedBy(11.dp)) {
            Glyph(R.drawable.ic_image_off, 17.dp, ink.mist)
            Text("${Fmt.many(n, "remote picture")} blocked. Loading ${if (n == 1) "it" else "them"} tells the sender that you opened this mail.", color = ink.ink2, style = Type.small)
        }
        Row(Modifier.padding(start = 20.dp), Arrangement.spacedBy(4.dp)) {
            Button("Show", kind = Kind.Quiet, small = true) { Core.scope.launch { r.body(id, all = true) } }
            if (from != null && from.address.isNotEmpty()) Button("Always show from this sender", kind = Kind.Quiet, small = true) {
                Core.scope.launch {
                    Lib.ask("pictures", "address" to from.address)
                    r.body(id, all = true)
                }
            }
        }
    }
}

@Composable
private fun Folded(name: String, on: Boolean, turn: (Boolean) -> Unit, content: @Composable () -> Unit) = Column {
    val way by animateFloatAsState(if (on) 180f else 0f, Calm.quick(), label = "fold")
    Row(Modifier.padding(start = Gap.edge - 8.dp, top = 6.dp).press(RoundedCornerShape(Round.m)) { turn(!on) }.padding(horizontal = 8.dp, vertical = 9.dp), Arrangement.spacedBy(6.dp), Alignment.CenterVertically) {
        Text(name, color = ink.ink3, style = Type.small)
        Glyph(R.drawable.ic_chevron_down, 13.dp, ink.ink4, Modifier.graphicsLayer { rotationZ = way })
    }
    if (on) content()
}

/** With the Calendar here: whether the time is free, and what can be answered. */
@Composable
private fun DateCard(v: Invite, dates: Dates) {
    var card by remember(v.ics) { mutableStateOf<Card?>(null) }
    var busy by remember { mutableStateOf("") }
    val turn = dates.turn
    LaunchedEffect(v.ics, turn) { runCatching { dates.look(v.ics, v.me, v.from)?.to<Card>() }.getOrNull()?.let { card = it } }
    fun put(say: String) {
        if (busy.isNotEmpty()) return
        busy = say.ifEmpty { "put" }
        Core.scope.launch {
            try {
                dates.put(v.ics, v.me, say)
                dates.look(v.ics, v.me, v.from)?.let { card = it.to() }
            } catch (e: Exception) {
                Say.failed(e)
            } finally {
                busy = ""
            }
        }
    }
    val c = card
    val shape = RoundedCornerShape(Round.l)
    Column(Modifier.padding(horizontal = Gap.edge, vertical = 8.dp).fillMaxWidth().background(ink.panel, shape).border(1.dp, ink.ruleStrong, shape).padding(16.dp), Arrangement.spacedBy(10.dp)) {
        Row(horizontalArrangement = Arrangement.spacedBy(9.dp), verticalAlignment = Alignment.CenterVertically) {
            Kicker(c?.head ?: "Invitation")
            if (c != null && c.there.isNotEmpty()) Text("In ${c.there}", color = ink.ink3, style = Type.tiny, maxLines = 1)
        }
        Column(verticalArrangement = Arrangement.spacedBy(3.dp)) {
            Title(c?.title ?: v.title, Type.h3, lines = 3)
            Text(c?.time ?: v.time, color = ink.ink2)
            val place = c?.place ?: v.place
            if (place.isNotEmpty()) Text(place, color = ink.ink3, style = Type.small)
        }
        if (c == null) return@Column
        if (c.day.isNotEmpty()) Row(horizontalArrangement = Arrangement.spacedBy(9.dp), verticalAlignment = Alignment.CenterVertically) {
            Glyph(if (c.clash) R.drawable.ic_triangle_alert else R.drawable.ic_calendar_check, 15.dp, if (c.clash) ink.shu else ink.moss)
            Text(c.day, color = if (c.clash) ink.shu else ink.ink2, style = Type.small)
        }
        if (c.note.isNotEmpty()) Text(c.note, color = ink.ink2, style = Type.small)
        FlowRow(horizontalArrangement = Arrangement.spacedBy(7.dp), verticalArrangement = Arrangement.spacedBy(7.dp)) {
            if (c.asks) listOf("yes" to "Going", "maybe" to "Maybe", "no" to "Not going").forEach { (k, w) ->
                val on = c.answer == k
                Button(w, icon = if (on) R.drawable.ic_check else null, kind = if (on || k == "yes" && c.answer.isEmpty()) Kind.Paper else Kind.Line, small = true, caps = false, busy = busy == k) { put(k) }
            }
            if (c.act.isNotEmpty()) Button(c.act, kind = if (c.asks) Kind.Quiet else Kind.Paper, small = true, caps = false, busy = busy == "put") { put("") }
            Button(if (c.there.isEmpty()) "See that day" else "Open in the calendar", kind = if (!c.asks && c.act.isEmpty()) Kind.Line else Kind.Quiet, small = true, caps = false) { dates.open(v.ics) }
        }
    }
}

@Composable
private fun Invited(v: Invite) {
    val dates = Modules.all.firstNotNullOfOrNull { it.dates }
    if (dates != null && v.ics.isNotEmpty()) return DateCard(v, dates)
    val shape = RoundedCornerShape(Round.m)
    Column(Modifier.padding(horizontal = Gap.edge, vertical = 8.dp).fillMaxWidth().background(ink.mossSoft, shape).padding(16.dp), Arrangement.spacedBy(8.dp)) {
        Row(horizontalArrangement = Arrangement.spacedBy(11.dp), verticalAlignment = Alignment.CenterVertically) {
            Glyph(R.drawable.ic_calendar_check, 18.dp, ink.moss)
            Title(v.title, Type.strong, lines = 3)
        }
        Facts(v.time, v.place, modifier = Modifier.padding(start = 29.dp), color = ink.ink2, lines = 4)
        if (v.at > 0) Row(Modifier.padding(start = 20.dp)) {
            Button("Add to calendar", kind = Kind.Quiet, small = true) {
                Window.start(
                    android.content.Intent(android.content.Intent.ACTION_INSERT).setData(android.provider.CalendarContract.Events.CONTENT_URI).putExtra(android.provider.CalendarContract.Events.TITLE, v.title)
                        .putExtra(android.provider.CalendarContract.EXTRA_EVENT_BEGIN_TIME, v.at * 1000).putExtra(android.provider.CalendarContract.Events.EVENT_LOCATION, v.place),
                )
            }
        }
    }
}

// ── files ───────────────────────────────────────────────────────────────────

internal fun fileIcon(kind: String, mime: String) = when {
    mime.startsWith("image/") -> R.drawable.ic_image
    mime.startsWith("video/") -> R.drawable.ic_film
    mime.startsWith("audio/") -> R.drawable.ic_volume_2
    kind.lowercase() in setOf("zip", "archive") -> R.drawable.ic_layers
    mime == "text/calendar" -> R.drawable.ic_calendar
    else -> R.drawable.ic_paperclip
}

@Composable
private fun FilesRow(id: Long, files: List<FileLine>) {
    var held by remember { mutableStateOf<FileLine?>(null) }
    Row(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = Gap.edge, vertical = 14.dp), Arrangement.spacedBy(10.dp)) {
        files.forEach { f ->
            val shape = RoundedCornerShape(Round.m)
            Column(Modifier.width(if (f.picture.isNotEmpty()) 150.dp else 190.dp).background(ink.panel, shape).border(1.dp, ink.rule, shape).press(shape, long = { held = f }) {
                if (f.picture.isNotEmpty()) {
                    val all = files.filter { it.picture.isNotEmpty() }
                    Viewer.show(all.map { Shot(it.picture, it.name, name = it.name) }, all.indexOf(f))
                } else held = f
            }) {
                if (f.picture.isNotEmpty()) Picture(f.picture, Modifier.fillMaxWidth().height(100.dp), RoundedCornerShape(topStart = Round.m, topEnd = Round.m))
                Row(Modifier.padding(11.dp), Arrangement.spacedBy(9.dp), Alignment.CenterVertically) {
                    if (f.picture.isEmpty()) Glyph(fileIcon(f.kind, f.mime), 18.dp, ink.ink2)
                    Column {
                        Text(f.name, style = Type.small.copy(fontWeight = FontWeight.W600), maxLines = 1, overflow = TextOverflow.MiddleEllipsis)
                        Text(listOf(f.kind, f.size).filter { it.isNotEmpty() }.joinToString("  ·  "), color = ink.ink3, style = Type.tiny, maxLines = 1)
                    }
                }
            }
        }
    }
    held?.let { f ->
        fun with(does: suspend (File, String, String) -> Unit): Unit = Core.scope.launch {
            val v = Lib.ask("file", "id" to id, "part" to f.part)
            does(File(v.s("path")), v.s("name"), v.s("mime"))
        }.let {}
        Sheet({ held = null }) { close ->
            val runs = Files.runs(f.name, f.mime)
            SheetTitle(f.name, note = listOf(f.kind, f.size).filter { it.isNotEmpty() }.joinToString("  ·  "))
            if (runs) Text("This kind of file can run code, so Tubcal won't open it. Only save it if you trust the sender.", Modifier.padding(horizontal = Gap.edge).padding(bottom = 10.dp), ink.ink2, style = Type.small)
            else Line("Open", R.drawable.ic_external_link) { close { with { p, n, m -> Files.open(p, n, m) } } }
            Line("Save to Downloads", R.drawable.ic_download) { close { with { p, n, m -> Files.keep(p, n, m); Say.it("Saved to Downloads") } } }
            Line("Share", R.drawable.ic_share) { close { with { p, n, m -> Files.share(p, n, m) } } }
        }
    }
}

// ── on its way out ──────────────────────────────────────────────────────────

/** A mail in the outbox: what it says, and a way to stop it. */
@Composable
fun Outgoing(e: Entry) {
    val id = e.arg.toLongOrNull() ?: 0
    var b by remember { mutableStateOf<Body?>(null) }
    LaunchedEffect(Desk.turn) {
        b = try {
            Lib.ask("out", "id" to id).to<Body>()
        } catch (_: tubcal.core.Trouble) {
            // sent meanwhile
            if (Nav.top.id == e.id) Nav.back()
            return@LaunchedEffect
        }
    }
    val state = rememberLazyListState()
    val o = b
    Column(Modifier.fillMaxSize()) {
        TopBar(o?.subject ?: "", scrolled(state, 40.dp, 70.dp))
        if (o == null) return@Column
        Flow(e, Modifier.weight(1f), state) {
            item("head") {
                Column(Modifier.padding(horizontal = Gap.edge).padding(bottom = 10.dp), Arrangement.spacedBy(10.dp)) {
                    Title(o.subject, Type.name, lines = 6)
                    Text(o.state, color = if (o.bad) ink.shu else ink.mist, style = Type.small)
                    Row(Modifier.padding(top = 4.dp), Arrangement.spacedBy(10.dp)) {
                        Button("Send now", Modifier.weight(1f), R.drawable.ic_send) { Core.scope.launch { Lib.ask("now", "out" to id); Desk.changed() } }
                        Button("Edit", Modifier.weight(1f), R.drawable.ic_pencil, Kind.Line) { Nav.replace("mail-write:out $id") }
                    }
                    Row(Modifier.padding(top = 12.dp), Arrangement.spacedBy(13.dp)) {
                        Mark(o.initial, o.tint)
                        Column {
                            Text(o.who, style = Type.strong)
                            Text(o.to, color = ink.ink3, style = Type.small)
                        }
                    }
                }
            }
            words("out", o, -id, null)
        }
    }
}

/** The mail as its servers handed it over. */
@Composable
fun Source(e: Entry) {
    val id = e.arg.toLongOrNull() ?: 0
    val text = e.load("source") { Lib.ask("source", "id" to id).text() }
    Page("Mail source", actions = { text.value?.let { t -> RoundButton(R.drawable.ic_share, "Share as text") { Window.share(t) } } }) {
        val t = text.value
        if (t == null) text.trouble?.let { Trouble(it, Modifier.padding(Gap.edge)) } ?: Box(Modifier.fillMaxSize(), Alignment.Center) { Breathing() }
        else {
            val lines = remember(t) { t.lines() }
            Flow(null) { items(lines) { Text(it, Modifier.padding(horizontal = 14.dp).semantics { contentDescription = it }, ink.ink2, style = Type.tiny.copy(fontFamily = tubcal.ui.Face.mono, fontSize = 11.sp)) } }
        }
    }
}

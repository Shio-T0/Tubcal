package tubcal.mail

import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.expandHorizontally
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkHorizontally
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import tubcal.R
import tubcal.core.*
import tubcal.core.Entry
import tubcal.ui.*

/** One list as it's shown: it stays with the page and reads itself again as mail changes. */
internal class Listing(val box: String, val only: String, val pile: Int, val query: String = "") {
    var got by mutableStateOf<Got?>(null)
    var trouble by mutableStateOf<String?>(null)
    private var limit = 60

    suspend fun load() = try {
        got = Lib.ask("list", "box" to box, "account" to only, "pile" to pile, "query" to query, "limit" to limit).to<Got>()
        trouble = null
    } catch (e: Trouble) {
        trouble = e.message
    }

    suspend fun more() {
        if (got?.more != true) return
        limit += 80
        load()
    }
}

private val piles = listOf("People", "Newsletters", "Notifications")

@Composable
fun Room(e: Entry) {
    val accounts = Desk.accounts ?: return
    if (accounts.isEmpty()) return Welcome(e)
    val box = Desk.box
    val only = Desk.only
    val piled = Set.piles && box == "inbox"
    // the counts on the tabs come with the first list
    val counts = remember { mutableStateOf<List<Int>>(emptyList()) }
    val tabs = if (piled) piles.mapIndexed { i, n -> Tab(n, counts.value.getOrNull(i)?.takeIf { it > 0 }?.let { if (it > 99) "99+" else "$it" } ?: "") } else listOf(Tab(""))
    var boxes by remember { mutableStateOf(false) }
    val picking = Desk.picked.isNotEmpty()
    BackHandler(box != "inbox" || picking) { if (picking) Desk.picked.clear() else Desk.to("inbox") }
    val states = remember { HashMap<String, LazyListState>() }
    var still by remember { mutableStateOf(true) }
    Box(Modifier.fillMaxSize()) {
        // another box is another set of pages
        key(piled) {
            RoomPage(e, "", "", tabs, head = { Head(only) { boxes = true } }) { tab ->
                val pile = if (piled) tab else -1
                val l = e.keep("$box $only $pile") { Listing(box, only, pile) }
                LaunchedEffect(l, Desk.turn, Set.piles) {
                    l.load()
                    l.got?.takeIf { it.piled }?.let { counts.value = it.piles }
                }
                val state = states.getOrPut("$box $only $pile") { LazyListState() }
                LaunchedEffect(state) { snapshotFlow { state.firstVisibleItemIndex == 0 }.collect { still = it } }
                Lines(l, state, only.isNotEmpty())
            }
        }
        AnimatedVisibility(!picking, Modifier.align(Alignment.BottomEnd).padding(18.dp), enter = fadeIn() + slideInVertically { it / 2 }, exit = fadeOut() + slideOutVertically { it / 2 }) { Write(still) }
        AnimatedVisibility(picking, Modifier.align(Alignment.BottomCenter).padding(12.dp), enter = fadeIn() + slideInVertically { it / 2 }, exit = fadeOut() + slideOutVertically { it / 2 }) { Picked("") }
    }
    Window.Foot(68.dp)
    if (boxes) BoxesSheet { boxes = false }
}

/** The box's name: pressed, it opens the others. */
@Composable
private fun Head(only: String, open: () -> Unit) = Row(Modifier.fillMaxWidth().padding(start = 12.dp, end = 8.dp, top = 14.dp, bottom = 6.dp), verticalAlignment = Alignment.Bottom) {
    Column(Modifier.weight(1f)) {
        val on = Desk.on
        val busy = Desk.busy
        Kicker(
            when {
                busy.isNotEmpty() -> busy
                only.isNotEmpty() -> on.find { it.id == only }?.name ?: ""
                on.size > 1 -> "All ${on.size} accounts"
                else -> on.firstOrNull()?.name ?: "Every account is switched off"
            },
            Modifier.padding(horizontal = 8.dp),
        )
        Row(Modifier.press(RoundedCornerShape(Round.m), label = "Other boxes and folders", does = open).padding(horizontal = 8.dp, vertical = 2.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
            Text(title(Desk.box), Modifier.weight(1f, fill = false).semantics { heading() }, ink.ink, style = Type.h1, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Glyph(R.drawable.ic_chevron_down, 20.dp, ink.ink3, Modifier.padding(top = 6.dp))
        }
    }
    if (Desk.box == "trash" || Desk.box == "junk") {
        var sure by remember { mutableStateOf(false) }
        RoundButton(R.drawable.ic_trash_2, "Delete everything here for good") { sure = true }
        if (sure) Sure("Empty ${title(Desk.box).lowercase()}?", "Everything in it is deleted for good, on the server too.", "Empty it", { sure = false }) {
            Core.scope.launch { Lib.ask("empty", "box" to Desk.box, "account" to Desk.only); Desk.changed() }
        }
    }
    RoundButton(R.drawable.ic_search, "Search your mail") { Nav.open("mail-find") }
}

internal fun title(box: String): String = (Desk.places.boxes + Desk.places.folders).find { it.key == box }?.label ?: when (box) {
    "inbox" -> "Inbox"
    "outbox" -> "Outbox"
    "snoozed" -> "Snoozed"
    else -> box.substringAfter('\u001f').substringAfterLast('/')
}

@Composable
internal fun Lines(l: Listing, state: LazyListState = rememberLazyListState(), alone: Boolean) {
    val got = l.got
    l.trouble?.let { return Trouble(it, Modifier.padding(Gap.edge)) }
    More(state) { Core.scope.launch { l.more() } }
    // in the middle of picking, nothing is asked again
    Flow(null, state = state, busy = Desk.busy.isNotEmpty() && l.query.isEmpty(), again = if (l.query.isEmpty()) Desk::look else null, pad = PaddingValues(bottom = 96.dp)) {
        item("top") {
            Column {
                // never without a height: the list would think it's further down
                Spacer(Modifier.height(1.dp))
                if (l.query.isEmpty()) Desk.troubled.forEach { Troubled(it) }
                if (got == null) Waiting()
                else if (got.rows.isEmpty()) Nothing(l, got)
            }
        }
        itemsIndexed(got?.rows.orEmpty(), { _, r -> r.name }) { i, r ->
            Column(Modifier.animateItem()) {
                if (r.day.isNotEmpty()) DayLine(r.day) else if (i > 0) Rule(Modifier.padding(start = 74.dp, end = Gap.edge))
                val conv = r.kind == "conv" && r.draft == 0L
                val gone = l.box == "trash" || l.box == "junk"
                Aside(Set.swipe && conv && Desk.picked.isEmpty() && !gone, { Desk.act("archive", listOf(r), query = l.query) }, { Desk.act("trash", listOf(r), query = l.query) }) {
                    RowLine(r, Desk.picked.isNotEmpty(), Desk.picked.containsKey(r.name), alone, if (!conv) null else ({ if (Desk.picked.remove(r.name) == null) Desk.picked[r.name] = r })) {
                        Desk.among = got?.rows.orEmpty()
                        r.open()
                    }
                }
            }
        }
    }
}

@Composable
private fun Waiting() = Column(Modifier.padding(horizontal = Gap.edge, vertical = 20.dp), Arrangement.spacedBy(26.dp)) {
    repeat(6) {
        Row(horizontalArrangement = Arrangement.spacedBy(14.dp)) {
            Ghost(Modifier.size(40.dp), CircleShape)
            Column(Modifier.weight(1f), Arrangement.spacedBy(8.dp)) {
                Ghost(Modifier.fillMaxWidth(0.45f).height(13.dp))
                Ghost(Modifier.fillMaxWidth(0.8f).height(13.dp))
            }
        }
    }
}

@Composable
private fun Nothing(l: Listing, got: Got) = when {
    l.query.isNotEmpty() -> Empty("Nothing found", "It looked through ${kept()} mail, which is kept on this phone.", R.drawable.ic_search)
    got.first && Desk.troubled.isEmpty() -> Box(Modifier.fillMaxWidth().padding(top = 90.dp), Alignment.Center) { Breathing("Getting your mail. The first time takes a minute.") }
    l.box == "inbox" -> Empty(if (l.pile > 0) "No ${piles[l.pile].lowercase()}" else "Nothing in your inbox", if (l.pile > 0) "" else "What you archive is in ${if (Desk.on.all { it.kind == "gmail" }) "All Mail" else "Archive"}.", R.drawable.ic_inbox)
    else -> Empty("Nothing here", "", R.drawable.ic_mail)
}

private fun kept() = when (Set.keep) { "1y" -> "the last year's"; "all" -> "all your"; "open" -> "your opened"; else -> "the last three months'" }

/** The one button over the list. Further down it's only its icon. */
@Composable
private fun Write(wide: Boolean) = Row(
    Modifier.shadow(10.dp, CircleShape).background(ink.paper, CircleShape).press(CircleShape, label = "Write a mail") { Desk.write() }.height(54.dp).padding(horizontal = 17.dp),
    verticalAlignment = Alignment.CenterVertically,
) {
    Glyph(R.drawable.ic_square_pen, 20.dp, ink.paperInk)
    AnimatedVisibility(wide, enter = expandHorizontally() + fadeIn(), exit = shrinkHorizontally() + fadeOut()) { Text("WRITE", Modifier.padding(start = 11.dp, end = 5.dp), ink.paperInk, style = Type.caps, maxLines = 1) }
}

/** What can be done to the conversations you picked. */
@Composable
internal fun Picked(query: String) {
    val rows = Desk.picked.values.toList()
    var more by remember { mutableStateOf(false) }
    val gone = Desk.box == "trash" || Desk.box == "junk"
    Row(
        Modifier.fillMaxWidth().shadow(12.dp, CircleShape).background(ink.raised, CircleShape).border(1.dp, ink.ruleStrong, CircleShape).padding(start = 6.dp, end = 6.dp).height(56.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        RoundButton(R.drawable.ic_x, "Pick none") { Desk.picked.clear() }
        Text("${rows.size}", Modifier.weight(1f).padding(start = 4.dp), style = Type.strong)
        if (gone) RoundButton(R.drawable.ic_inbox, "Back to the inbox") { Desk.act("inbox", rows, query = query) }
        else RoundButton(R.drawable.ic_archive, "Archive") { Desk.act("archive", rows, query = query) }
        RoundButton(R.drawable.ic_trash_2, if (Desk.box == "trash") "Delete for good" else "To the bin") { if (Desk.box == "trash") more = true else Desk.act("trash", rows, query = query) }
        val unread = rows.any { it.unread }
        RoundButton(if (unread) R.drawable.ic_mail_open else R.drawable.ic_mail, if (unread) "Mark read" else "Mark unread") { Desk.act(if (unread) "read" else "unread", rows, query = query) }
        RoundButton(R.drawable.ic_ellipsis, "More") { more = true }
    }
    if (more) {
        // folders belong to an account: mail of two can't go to one
        val folders = rows.map { it.account }.distinct().singleOrNull()?.let { a -> Desk.places.folders.filter { it.account == a && it.open && it.key != Desk.box } }.orEmpty()
        MoreSheet(rows, rows.any { !it.starred }, null, folders.map { JsonPlace(it.key.substringAfter('\u001f'), it.label) }, query) { more = false }
    }
}

/** The rest of what can be done to conversations: from a list or from one that's open. */
@Composable
internal fun MoreSheet(rows: List<Row>, star: Boolean, pile: Int?, places: List<JsonPlace>, query: String, then: () -> Unit = {}, extra: @Composable ColumnScope.((() -> Unit) -> Unit) -> Unit = {}, away: () -> Unit) {
    var step by remember { mutableStateOf("") }
    val box = Desk.box
    Sheet(away) { close ->
        when (step) {
            "snooze" -> {
                val times by produceState(emptyList<Triple<String, String, String>>()) { value = Lib.ask("snoozes").asList.objs().map { Triple(it.s("key"), it.s("label"), it.s("when")) } }
                SheetTitle("When should it come back?", note = "It's out of the inbox on this phone until then, and comes back unread by itself.")
                times.forEach { (k, l, w) -> Line(l, R.drawable.ic_clock, w) { close { Desk.act("snooze", rows, k, query, then) } } }
            }
            "move" -> {
                SheetTitle("Move to")
                places.forEach { p -> Line(p.label, R.drawable.ic_folder) { close { Desk.act("folder", rows, p.path, query, then) } } }
            }
            "pile" -> {
                SheetTitle("Where does their mail go?", note = "From now on, and what's here already.")
                piles.forEachIndexed { i, n -> Line(n, chosen = i == pile) { close { Desk.act("pile", rows, "$i", query) } } }
            }
            "destroy" -> {
                SheetTitle("Delete for good?", note = "${if (rows.size == 1) "The conversation is" else "These ${rows.size} conversations are"} gone from the server too, and can't be brought back.")
                Row(Modifier.padding(horizontal = Gap.edge, vertical = 6.dp), Arrangement.spacedBy(10.dp)) {
                    Button("Not now", Modifier.weight(1f), kind = Kind.Line, caps = false) { close {} }
                    Button("Delete", Modifier.weight(1f), kind = Kind.Danger, caps = false) { close { Desk.act("destroy", rows, query = query, then = then) } }
                }
            }
            else -> {
                Line(if (star) "Star" else "Take the star off", if (star) R.drawable.ic_star else R.drawable.ic_star_fill) { close { Desk.act("star", rows, query = query) } }
                if (box == "snoozed") Line("Bring it back now", R.drawable.ic_inbox) { close { Desk.act("snooze", rows, "0", query, then) } }
                else Line("Snooze", R.drawable.ic_alarm_clock) { step = "snooze" }
                if (places.isNotEmpty()) Line("Move to a folder", R.drawable.ic_folder_input) { step = "move" }
                if (pile != null || rows.isNotEmpty() && box == "inbox" && Set.piles) Line("People, newsletters or notifications", R.drawable.ic_layers, "Where mail from ${if (rows.size == 1) rows[0].who else "them"} goes") { step = "pile" }
                if (box == "junk") Line("Not spam", R.drawable.ic_inbox) { close { Desk.act("inbox", rows, query = query, then = then) } }
                else Line("Spam", R.drawable.ic_shield_alert) { close { Desk.act("junk", rows, query = query, then = then) } }
                extra(close)
                if (box == "trash") Line("Delete for good", R.drawable.ic_trash_2, danger = true) { step = "destroy" }
            }
        }
    }
}

// ── the boxes ───────────────────────────────────────────────────────────────

private fun icon(key: String) = when (key) {
    "inbox" -> R.drawable.ic_inbox
    "starred" -> R.drawable.ic_star
    "snoozed" -> R.drawable.ic_alarm_clock
    "drafts" -> R.drawable.ic_file_pen
    "sent" -> R.drawable.ic_send
    "outbox" -> R.drawable.ic_clock_arrow_up
    "archive" -> R.drawable.ic_archive
    "junk" -> R.drawable.ic_shield_alert
    "trash" -> R.drawable.ic_trash_2
    else -> R.drawable.ic_folder
}

@Composable
private fun BoxesSheet(away: () -> Unit) {
    LaunchedEffect(Unit) { Desk.lay() }
    Sheet(away) { close ->
        val on = Desk.on
        if (on.size > 1) {
            Row(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = Gap.edge).padding(bottom = 12.dp), Arrangement.spacedBy(8.dp)) {
                Chip("All", Desk.only.isEmpty()) { Desk.alone("") }
                on.forEach { a -> Chip(a.name, Desk.only == a.id) { Desk.alone(a.id) } }
            }
        }
        val p = Desk.places
        p.boxes.forEach { b ->
            Line(b.label, icon(b.key), chosen = b.key == Desk.box, end = { Count(b) }) { close { Desk.to(b.key) } }
        }
        p.folders.groupBy { it.account }.forEach { (_, folders) ->
            Kicker(if (p.folders.distinctBy { it.account }.size > 1) folders[0].of else "Folders", Modifier.padding(horizontal = Gap.edge).padding(top = 20.dp, bottom = 6.dp))
            folders.forEach { f ->
                Line(f.label, R.drawable.ic_folder, modifier = Modifier.padding(start = (f.depth * 18).dp), on = f.open, chosen = f.key == Desk.box, end = { Count(f) }) { close { Desk.to(f.key) } }
            }
        }
        Rule(Modifier.padding(horizontal = Gap.edge, vertical = 10.dp))
        Line("Accounts and settings", R.drawable.ic_settings) { close { Nav.open("settings:mail") } }
    }
}

@Composable
private fun Count(p: Place) {
    if (p.count > 0) { if (p.loud) Pill("${p.count}") else Text("${p.count}", color = ink.ink3, style = Type.small) }
    if (p.key == Desk.box) Glyph(R.drawable.ic_check, 18.dp, ink.ink, Modifier.padding(start = 10.dp))
}

// ── nobody's mail yet ───────────────────────────────────────────────────────

@Composable
private fun Welcome(e: Entry) = RoomPage(e, "Mail", "", listOf(Tab(""))) {
    Flow(e) {
        item {
            Column(Modifier.padding(horizontal = Gap.edge).padding(top = 14.dp, bottom = 6.dp), Arrangement.spacedBy(10.dp)) {
                Title("Your accounts, read and written here", Type.name, lines = 3)
                Text("Tubcal talks to your mail's own servers, and keeps a copy on this phone so it opens at once and can be read offline. Passwords are sealed with a key that never leaves the phone.", color = ink.ink2, style = Type.body)
            }
        }
        item { AddAccount() }
    }
}

// ── search ──────────────────────────────────────────────────────────────────

/** Through the mail kept here: every folder, or the one you're in. */
@Composable
fun FindMail(e: Entry) {
    var words by rememberSaveable { mutableStateOf("") }
    var asked by rememberSaveable { mutableStateOf("") }
    LaunchedEffect(words) {
        if (words.isNotEmpty()) delay(260)
        asked = words.trim()
    }
    val picking = Desk.picked.isNotEmpty()
    BackHandler(picking) { Desk.picked.clear() }
    Box(Modifier.fillMaxSize()) {
        Column(Modifier.fillMaxSize()) {
            Row(Modifier.statusBarsPadding().padding(start = 6.dp, end = Gap.edge, top = 8.dp, bottom = 8.dp), Arrangement.spacedBy(4.dp), Alignment.CenterVertically) {
                RoundButton(R.drawable.ic_arrow_left, "Back") { Nav.back() }
                Search(words, { words = it }, if (Desk.box in setOf("junk", "trash", "drafts") || Desk.box.startsWith("folder:")) "Search in ${title(Desk.box)}" else "Search all your mail", Modifier.weight(1f), open = true)
            }
            if (asked.length < 2) Text("Names, addresses, subjects and what the mail says. It looks through ${kept()} mail, which is kept on this phone.", Modifier.padding(horizontal = Gap.edge, vertical = 12.dp), ink.ink3, style = Type.small)
            else {
                val l = e.keep(asked) { Listing(Desk.box, Desk.only, -1, asked) }
                LaunchedEffect(l, Desk.turn) { l.load() }
                Lines(l, alone = Desk.only.isNotEmpty())
            }
        }
        AnimatedVisibility(picking, Modifier.align(Alignment.BottomCenter).padding(12.dp), enter = fadeIn(), exit = fadeOut()) { Picked(asked) }
        if (picking) Window.Foot(68.dp)
    }
}

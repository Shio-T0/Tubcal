package tubcal.chat

import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.expandHorizontally
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkHorizontally
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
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
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonObject
import tubcal.R
import tubcal.core.*
import tubcal.core.Entry
import tubcal.ui.*

internal val filters = listOf("all" to "All", "people" to "People", "groups" to "Groups", "unread" to "Unread")

/** The space you're looking in, by its key. Empty: everywhere. */
private var inside by mutableStateOf("")

/** One list as it's shown. It stays with the page and reads itself again as conversations change. */
private class Convs(val filter: String, val space: String) {
    var got by mutableStateOf<Listed?>(null)

    suspend fun load() {
        got = Lib.ask("list", "filter" to filter, "space" to space).to<Listed>()
    }
}

@Composable
fun Room(e: Entry) {
    if (Desk.trouble.isNotEmpty()) return RoomPage(e, "Chat", "", listOf(Tab(""))) { Empty("Your chats can't be opened", Desk.trouble, R.drawable.ic_lock) }
    val accounts = Desk.accounts ?: return
    if (accounts.isEmpty()) return Welcome(e)
    val space = Desk.all.spaces.find { it.key == inside }
    BackHandler(space != null) { inside = "" }
    var spaces by remember { mutableStateOf(false) }
    val unread = Desk.all.unread
    val tabs = filters.map { (k, n) -> Tab(n, if (k == "unread" && unread > 0) if (unread > 99) "99+" else "$unread" else "") }
    val states = remember { HashMap<String, LazyListState>() }
    var still by remember { mutableStateOf(true) }
    Box(Modifier.fillMaxSize()) {
        RoomPage(e, "", "", tabs, head = { Head(space, accounts) { spaces = true } }) { tab ->
            val filter = filters[tab].first
            val l = e.keep("$filter $inside") { Convs(filter, inside) }
            LaunchedEffect(l, Desk.turn) { l.load() }
            val state = states.getOrPut("$filter $inside") { LazyListState() }
            LaunchedEffect(state) { snapshotFlow { state.firstVisibleItemIndex == 0 }.collect { still = it } }
            Convs(l, state)
        }
        Row(
            Modifier.align(Alignment.BottomEnd).padding(18.dp).shadow(10.dp, CircleShape).background(ink.paper, CircleShape).press(CircleShape, label = "New conversation") { Nav.open("chat-new") }.height(54.dp).padding(horizontal = 17.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Glyph(R.drawable.ic_square_pen, 20.dp, ink.paperInk)
            AnimatedVisibility(still, enter = expandHorizontally() + fadeIn(), exit = shrinkHorizontally() + fadeOut()) { Text("NEW", Modifier.padding(start = 11.dp, end = 5.dp), ink.paperInk, style = Type.caps, maxLines = 1) }
        }
    }
    Window.Foot(68.dp)
    if (spaces) SpacesSheet { spaces = false }
}

/** Where you look: everywhere, or in one space. Pressed, it opens the others. */
@Composable
private fun Head(space: Space?, accounts: List<Account>, open: () -> Unit) = Row(Modifier.fillMaxWidth().padding(start = 12.dp, end = 8.dp, top = 14.dp, bottom = 6.dp), verticalAlignment = Alignment.Bottom) {
    Column(Modifier.weight(1f)) {
        val state = accounts.firstOrNull { it.state.isNotEmpty() }
        Kicker(
            when {
                state != null -> if (accounts.size > 1) "${state.name}: ${state.state}" else state.state
                space != null -> "Space"
                accounts.size > 1 -> "All ${accounts.size} accounts"
                else -> accounts[0].name
            },
            Modifier.padding(horizontal = 8.dp),
        )
        val many = Desk.all.spaces.isNotEmpty()
        Row((if (many) Modifier.press(RoundedCornerShape(Round.m), label = "Spaces", does = open) else Modifier).padding(horizontal = 8.dp, vertical = 2.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
            Text(space?.name ?: "Chat", Modifier.weight(1f, fill = false).semantics { heading() }, ink.ink, style = Type.h1, maxLines = 1, overflow = TextOverflow.Ellipsis)
            if (many) Glyph(R.drawable.ic_chevron_down, 20.dp, ink.ink3, Modifier.padding(top = 6.dp))
        }
    }
    RoundButton(R.drawable.ic_search, "Find a conversation or a message") { Nav.open("chat-find") }
}

@Composable
private fun SpacesSheet(away: () -> Unit) = Sheet(away) { close ->
    SheetTitle("Spaces", note = "Rooms that belong together, as whoever made the space sorted them.")
    Line("Everything", R.drawable.ic_message_square, chosen = inside.isEmpty()) { close { inside = "" } }
    Desk.all.spaces.forEach { s ->
        Row(Modifier.fillMaxWidth().press(does = { close { inside = s.key } }).padding(start = Gap.edge, end = 10.dp).heightIn(min = 58.dp), Arrangement.spacedBy(14.dp), Alignment.CenterVertically) {
            Who(s.face, s.crest, 34.dp, tile = true)
            Column(Modifier.weight(1f)) {
                Text(s.name, style = if (s.key == inside) Type.strong else Type.body, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Text(Fmt.many(s.rooms, "conversation"), color = ink.ink3, style = Type.small)
            }
            if (s.new > 0) Pill("${s.new}")
            RoundButton(R.drawable.ic_compass, "Every room in ${s.name}") { close { Nav.open("chat-inside:${s.key}") } }
        }
    }
}

@Composable
private fun Convs(l: Convs, state: LazyListState) {
    val got = l.got
    var low by rememberSaveable { mutableStateOf(false) }
    Flow(null, state = state, pad = PaddingValues(bottom = 96.dp)) {
        item("top") {
            Column {
                Spacer(Modifier.height(1.dp))
                if (l.filter == "all" && l.space.isEmpty()) {
                    Desk.banner?.let { Told(it) }
                    if (Set.closed.isEmpty()) Closed()
                }
                if (got == null || got.came == 0 && got.rows.isEmpty()) Box(Modifier.fillMaxWidth().padding(top = 90.dp), Alignment.Center) { Breathing("Getting your conversations") }
                else if (got.rows.isEmpty() && (got.asks.isEmpty() || l.filter != "all")) Nothing(l, got)
            }
        }
        if (got == null) return@Flow
        if (l.space.isEmpty() && l.filter != "groups" && l.filter != "people") items(got.asks, { "ask ${it.key}" }) { Asked(it, Modifier.animateItem()) }
        val pinned = got.rows.filter { it.pinned }
        val rest = got.rows.filter { !it.pinned && !it.low }
        val aside = got.rows.filter { !it.pinned && it.low }
        if (pinned.isNotEmpty()) item("pinned") { Part("Pinned", R.drawable.ic_pin) }
        items(pinned, { it.key }) { ConvRow(it, Modifier.animateItem()) }
        if (pinned.isNotEmpty() && rest.isNotEmpty()) item("rest") { Part("Everything else") }
        items(rest, { it.key }) { ConvRow(it, Modifier.animateItem()) }
        if (aside.isNotEmpty()) {
            item("low") {
                Row(Modifier.fillMaxWidth().press(label = if (low) "Fold" else "Unfold") { low = !low }.padding(horizontal = Gap.edge, vertical = 14.dp), verticalAlignment = Alignment.CenterVertically) {
                    Kicker("Low priority", Modifier.weight(1f))
                    Text("${aside.size}", color = ink.ink3, style = Type.tiny)
                    Glyph(if (low) R.drawable.ic_chevron_up else R.drawable.ic_chevron_down, 16.dp, ink.ink3, Modifier.padding(start = 8.dp))
                }
            }
            if (low) items(aside, { it.key }) { ConvRow(it, Modifier.animateItem()) }
        }
    }
}

@Composable
private fun Part(text: String, icon: Int? = null) = Row(Modifier.fillMaxWidth().padding(horizontal = Gap.edge).padding(top = 16.dp, bottom = 4.dp), Arrangement.spacedBy(7.dp), Alignment.CenterVertically) {
    if (icon != null) Glyph(icon, 12.dp, ink.ink3)
    Kicker(text)
}

@Composable
private fun Nothing(l: Convs, got: Listed) = when {
    l.filter == "unread" -> Empty("Nothing unread", "", R.drawable.ic_check_check)
    l.space.isNotEmpty() -> Empty("You're in none of its rooms", "", R.drawable.ic_compass, action = "See its rooms") { Nav.open("chat-inside:${l.space}") }
    got.known == 0 -> Empty("No conversations yet", "Start one with somebody's name or Matrix address.", R.drawable.ic_message_square, action = "Write to somebody") { Nav.open("chat-new") }
    else -> Empty(if (l.filter == "people") "Nobody here yet" else "No groups yet", "", R.drawable.ic_users)
}

/** A conversation in the list. Held, it says what can be done with it. */
@Composable
internal fun ConvRow(c: Conv, modifier: Modifier = Modifier) {
    var held by remember { mutableStateOf(false) }
    Row(modifier.fillMaxWidth().press(long = { held = true }, does = c::open).padding(horizontal = Gap.edge, vertical = 11.dp), Arrangement.spacedBy(14.dp), Alignment.CenterVertically) {
        Who(c.face, c.crest, 48.dp, tile = !c.direct)
        Column(Modifier.weight(1f), Arrangement.spacedBy(3.dp)) {
            Row(Modifier, Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
                Row(Modifier.weight(1f), Arrangement.spacedBy(7.dp), Alignment.CenterVertically) {
                    Text(c.name, Modifier.weight(1f, fill = false), style = Type.title.copy(fontWeight = if (c.new) FontWeight.W600 else FontWeight.W500), maxLines = 1, overflow = TextOverflow.Ellipsis)
                    if (!c.encrypted) Glyph(R.drawable.ic_lock_open, 12.dp, ink.ink4, label = "Not encrypted")
                    if (c.ring == "never") Glyph(R.drawable.ic_volume_x, 13.dp, ink.ink4, label = "No notices")
                }
                Text(c.time, color = if (c.loud > 0) ink.shu else ink.ink3, style = Type.tiny, maxLines = 1)
            }
            Row(Modifier, Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
                if (c.going == 1) Glyph(R.drawable.ic_clock, 12.dp, ink.ink3, label = "Being sent")
                if (c.going == 2) Glyph(R.drawable.ic_triangle_alert, 13.dp, ink.shu, label = "Not sent")
                Text(
                    buildAnnotatedString {
                        if (c.draft) withStyle(SpanStyle(ink.shu)) { append("Draft: ") }
                        else if (c.who.isNotEmpty()) withStyle(SpanStyle(ink.ink3)) { append("${c.who}: ") }
                        append(c.words)
                    },
                    Modifier.weight(1f), if (c.new) ink.ink2 else ink.ink3, style = Type.small, maxLines = 1, overflow = TextOverflow.Ellipsis,
                )
                when {
                    c.mentions > 0 -> Pill("@ ${c.mentions}")
                    c.loud > 0 -> Pill(if (c.loud > 99) "99+" else "${c.loud}")
                    c.new -> Dot(ink.ink3, size = 7.dp)
                }
            }
            if (c.whose.isNotEmpty()) Text(c.whose, color = ink.ink4, style = Type.tiny, maxLines = 1)
        }
    }
    if (held) ConvSheet(c) { held = false }
}

internal val rings = listOf("all" to "Every message", "mentions" to "When I'm named", "never" to "Nothing")

@Composable
private fun ConvSheet(c: Conv, away: () -> Unit) {
    var step by remember { mutableStateOf("") }
    Sheet(away) { close ->
        when (step) {
            "ring" -> {
                SheetTitle("Tell me about", c.name)
                rings.forEach { (k, n) -> Line(n, chosen = c.ring == k) { close { Desk.act("ring", "key" to c.key, "how" to k) } } }
            }
            "leave" -> {
                SheetTitle("Leave ${c.name}?", note = if (c.direct) "The conversation goes from your list on every device. They see that you left." else "To come back you may need an invitation.")
                Row(Modifier.padding(horizontal = Gap.edge, vertical = 6.dp), Arrangement.spacedBy(10.dp)) {
                    Button("Not now", Modifier.weight(1f), kind = Kind.Line, caps = false) { close {} }
                    Button("Leave", Modifier.weight(1f), kind = Kind.Danger, caps = false) { close { Desk.act("leave", "key" to c.key) { Say.it("You left ${c.name}") } } }
                }
            }
            else -> {
                SheetTitle(c.name, c.whose)
                Line(if (c.pinned) "Take it off the top" else "Keep it at the top", R.drawable.ic_pin) { close { Desk.act("pin", "key" to c.key, "on" to !c.pinned) } }
                if (c.new) Line("Mark as read", R.drawable.ic_check_check) { close { Desk.act("seen", "key" to c.key) { Chat.gone(c.key) } } }
                else Line("Mark as unread", R.drawable.ic_mail) { close { Desk.act("mark", "key" to c.key, "on" to true) } }
                Line("Notices", R.drawable.ic_bell, rings.first { it.first == c.ring }.second) { step = "ring" }
                Line("About it", R.drawable.ic_info) { close { Nav.open("chat-about:${c.key}") } }
                Line("Leave", R.drawable.ic_log_out, danger = true) { step = "leave" }
            }
        }
    }
}

/** Somebody asks you in. Nobody's told that you've seen it. */
@Composable
private fun Asked(a: Ask, modifier: Modifier) = Slip(modifier.padding(horizontal = 14.dp, vertical = 6.dp).fillMaxWidth(), does = { Nav.open("chat-talk:${a.key}") }) {
    Row(horizontalArrangement = Arrangement.spacedBy(14.dp), verticalAlignment = Alignment.CenterVertically) {
        Who(a.face, a.crest, 44.dp, tile = !a.direct)
        Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
            Kicker(if (a.whose.isEmpty()) "Invitation" else "Invitation · ${a.whose}", color = ink.shu)
            Title(a.name, Type.title, lines = 1)
            Text(a.words, color = ink.ink2, style = Type.small, maxLines = 2, overflow = TextOverflow.Ellipsis)
        }
    }
    if (a.topic.isNotEmpty()) Text(a.topic, Modifier.padding(top = 10.dp), ink.ink3, style = Type.small, maxLines = 2, overflow = TextOverflow.Ellipsis)
    Row(Modifier.padding(top = 14.dp), Arrangement.spacedBy(9.dp)) { Answers(a.key) { if (a.space) Nav.open("chat-inside:${a.key}") } }
}

@Composable
internal fun RowScope.Answers(key: String, then: () -> Unit = {}) {
    var busy by remember { mutableStateOf("") }
    fun say(yes: Boolean) {
        busy = if (yes) "yes" else "no"
        Core.scope.launch {
            try {
                Lib.ask("answer", "key" to key, "yes" to yes)
                Chat.gone(key)
                if (yes) then() else Say.it("Declined")
            } finally {
                busy = ""
            }
        }
    }
    Button("Decline", Modifier.weight(1f), kind = Kind.Line, caps = false, busy = busy == "no") { say(false) }
    Button("Accept", Modifier.weight(1f), caps = false, busy = busy == "yes") { say(true) }
}

/** What's worth doing about an account. */
@Composable
private fun Told(b: Banner) = Column(Modifier.padding(horizontal = 14.dp, vertical = 8.dp).fillMaxWidth().background(if (b.kind == "sign") ink.shuSoft else ink.panel, RoundedCornerShape(Round.l)).border(1.dp, if (b.kind == "sign") ink.shu.copy(alpha = 0.3f) else ink.rule, RoundedCornerShape(Round.l)).padding(16.dp), Arrangement.spacedBy(12.dp)) {
    Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        Glyph(if (b.kind == "sign") R.drawable.ic_unplug else if (b.kind == "confirm") R.drawable.ic_shield_alert else R.drawable.ic_key_round, 19.dp, if (b.kind == "sign") ink.shu else ink.gold)
        Text(b.words, Modifier.weight(1f), ink.ink, style = Type.small)
    }
    Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(8.dp, Alignment.End)) {
        if (b.kind == "recovery") Button("Not now", kind = Kind.Quiet, small = true) { Set.later += "\n${b.account}" }
        Button(b.act, kind = Kind.Soft, small = true) {
            when (b.kind) {
                "sign" -> Nav.open("chat-sign:${b.user}")
                "confirm" -> Proof.device(b.account)
                else -> Proof.make(b.account)
            }
        }
    }
}

internal val ways = listOf("push" to "Straight away", "15" to "Every quarter of an hour", "off" to "Not at all")
internal const val WAYS = "Straight away, Tubcal keeps its connection to your server open and Android shows a small standing notice for it. Nothing goes through Google. It uses a little more battery."

/** Asked once, after the first sign-in. */
@Composable
private fun Closed() = Slip(Modifier.padding(horizontal = 14.dp, vertical = 8.dp).fillMaxWidth()) {
    Text("When Tubcal is closed, look for messages", style = Type.title)
    Text(WAYS, Modifier.padding(top = 6.dp, bottom = 10.dp), ink.ink2, style = Type.small)
    ways.forEach { (k, n) ->
        Row(Modifier.fillMaxWidth().heightIn(min = 46.dp).press(RoundedCornerShape(Round.m)) { Set.closed = k; if (k != "off") Window.notices() }, Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
            Box(Modifier.size(18.dp).border(1.5.dp, ink.ink3, CircleShape))
            Text(n, style = Type.body)
        }
    }
    Text("You can change it in Settings.", Modifier.padding(top = 6.dp), ink.ink3, style = Type.tiny)
}

// ── finding ─────────────────────────────────────────────────────────────────

/** Conversations by name, and what was said in them as far as it's on this phone. */
@Composable
fun FindPage(e: Entry) {
    var words by rememberSaveable { mutableStateOf("") }
    var asked by rememberSaveable { mutableStateOf("") }
    LaunchedEffect(words) {
        if (words.isNotEmpty()) delay(250)
        asked = words.trim()
    }
    val said by produceState<List<JsonObject>?>(null, asked) {
        value = null
        if (asked.length > 1) value = Lib.ask("search", "words" to asked, "most" to 40).asList.objs()
    }
    Column(Modifier.fillMaxSize()) {
        Row(Modifier.statusBarsPadding().padding(start = 6.dp, end = Gap.edge, top = 8.dp, bottom = 8.dp), Arrangement.spacedBy(4.dp), Alignment.CenterVertically) {
            RoundButton(R.drawable.ic_arrow_left, "Back") { Nav.back() }
            Search(words, { words = it }, "People, rooms and messages", Modifier.weight(1f), open = true)
        }
        if (asked.isEmpty()) return@Column Text("Messages are looked for in what's kept on this phone. Your server isn't asked.", Modifier.padding(horizontal = Gap.edge, vertical = 12.dp), ink.ink3, style = Type.small)
        val named = Desk.all.rows.filter { it.name.contains(asked, true) }.take(12)
        Flow(e) {
            item("top") { Spacer(Modifier.height(1.dp)) }
            items(named, { it.key }) { ConvRow(it) }
            val l = said ?: return@Flow
            if (l.isNotEmpty()) item("said") { Part("In messages") }
            items(l) { x -> SaidRow(x) }
            if (l.isEmpty() && named.isEmpty() && asked.length > 1) item("none") { Empty("Nothing found", "", R.drawable.ic_search) }
        }
    }
}

@Composable
private fun SaidRow(x: JsonObject) = Row(
    Modifier.fillMaxWidth().press {
        Talking.seek = x.s("event")
        Nav.open("chat-talk:${x.s("key")}")
    }.padding(horizontal = Gap.edge, vertical = 11.dp),
    Arrangement.spacedBy(14.dp),
) {
    Who(x.s("face"), x.s("crest"), 40.dp)
    Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(x.s("name"), Modifier.weight(1f), style = Type.small.copy(fontWeight = FontWeight.W600), maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(x.s("when"), color = ink.ink3, style = Type.tiny)
        }
        Text(if (x.s("who") == x.s("name")) x.s("words") else "${x.s("who")}: ${x.s("words")}", color = ink.ink2, style = Type.small, maxLines = 3, overflow = TextOverflow.Ellipsis)
    }
}

/** Something another app shared: who is it for? */
@Composable
fun GivePage(e: Entry) {
    val g = Given.it
    var words by rememberSaveable { mutableStateOf("") }
    Page("Send it to") {
        if (Desk.accounts.isNullOrEmpty()) return@Page Empty("Nobody to send it to yet", "Sign in to Chat first.", R.drawable.ic_message_square, action = "Sign in") { Nav.open("chat-sign") }
        Column {
            Search(words, { words = it }, "Find a conversation", Modifier.padding(horizontal = Gap.edge, vertical = 8.dp))
            Flow(e) {
                item("top") {
                    if (g != null) Text(
                        listOf(g.text.take(160), if (g.files.isNotEmpty()) Fmt.many(g.files.size, "file") else "").filter { it.isNotEmpty() }.joinToString(" · "),
                        Modifier.padding(horizontal = Gap.edge, vertical = 6.dp), ink.ink3, style = Type.small, maxLines = 3, overflow = TextOverflow.Ellipsis,
                    )
                    Spacer(Modifier.height(1.dp))
                }
                items(Desk.all.rows.filter { it.name.contains(words.trim(), true) }, { it.key }) { c ->
                    Row(Modifier.fillMaxWidth().press { Nav.replace("chat-talk:${c.key}") }.padding(horizontal = Gap.edge, vertical = 9.dp), Arrangement.spacedBy(14.dp), Alignment.CenterVertically) {
                        Who(c.face, c.crest, 42.dp, tile = !c.direct)
                        Column(Modifier.weight(1f)) {
                            Title(c.name, lines = 1)
                            Text(listOf(if (c.encrypted) "Encrypted" else "Not encrypted", c.whose).filter { it.isNotEmpty() }.joinToString(" · "), color = ink.ink3, style = Type.small)
                        }
                    }
                }
            }
        }
    }
}

// ── on the Today page ───────────────────────────────────────────────────────

@Composable
internal fun OnToday() = Column {
    val l = Desk.all
    val n = Desk.count
    tubcal.pages.RoomHead("chat", if (n == 1) "One new message" else "$n new messages")
    val shape = RoundedCornerShape(Round.l)
    if (Set.lock && !Door.open) return@Column Row(Modifier.padding(horizontal = 14.dp).fillMaxWidth().background(ink.panel, shape).border(1.dp, ink.rule, shape).press(shape) { Nav.open("chat") }.padding(18.dp), Arrangement.spacedBy(12.dp)) {
        Glyph(R.drawable.ic_lock, 18.dp, ink.ink3)
        Text("Open Chat to read them", style = Type.body)
    }
    Column(Modifier.padding(horizontal = 14.dp).fillMaxWidth().background(ink.panel, shape).border(1.dp, ink.rule, shape).padding(vertical = 4.dp)) {
        var i = 0
        l.asks.take(2).forEach { a -> One(i++ > 0, a.face, a.crest, !a.direct, a.name, "", a.words) { Nav.open("chat-talk:${a.key}") } }
        l.rows.filter { it.loud > 0 }.take(4 - l.asks.size.coerceAtMost(2)).forEach { c ->
            One(i++ > 0, c.face, c.crest, !c.direct, c.name, c.time, if (c.who.isEmpty()) c.words else "${c.who}: ${c.words}", c.loud) { c.open() }
        }
    }
}

@Composable
private fun One(rule: Boolean, face: String, crest: String, tile: Boolean, name: String, time: String, words: String, new: Int = 0, open: () -> Unit) {
    if (rule) Rule(Modifier.padding(start = 66.dp, end = 18.dp))
    Row(Modifier.fillMaxWidth().press(does = open).padding(horizontal = 14.dp, vertical = 11.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
        Who(face, crest, 38.dp, tile = tile)
        Column(Modifier.weight(1f), Arrangement.spacedBy(1.dp)) {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(name, Modifier.weight(1f), style = Type.small.copy(fontWeight = FontWeight.W700), maxLines = 1, overflow = TextOverflow.Ellipsis)
                Text(time, color = ink.ink3, style = Type.tiny)
            }
            Text(words, color = ink.ink2, style = Type.small, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        if (new > 1) Pill("$new")
    }
}

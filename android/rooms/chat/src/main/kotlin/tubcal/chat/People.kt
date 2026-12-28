package tubcal.chat

import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withLink
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonNull
import tubcal.R
import tubcal.core.*
import tubcal.core.Entry
import tubcal.ui.*
import tubcal.ui.Trouble

@Serializable
data class Human(
    val id: String, val name: String = "", val face: String = "", val sure: String = "", val role: String = "", val me: Boolean = false, val ignored: Boolean = false,
    // only on their own page
    val note: String = "", val may_remove: Boolean = false, val here: Boolean = false,
)

@Serializable
data class Room(
    val address: String = "", val id: String = "", val key: String = "", val name: String = "", val topic: String = "", val note: String = "", val face: String = "",
    /** You're in it already. */
    val inside: Boolean = false,
    /** How you get in: "open", "ask", or only by an "invite". */
    val door: String = "", val space: Boolean = false, val via: List<String> = emptyList(),
)

// ── somebody or something new ───────────────────────────────────────────────

/** Which account it's from, when there are several. */
@Composable
private fun As(on: String, does: (String) -> Unit) {
    val all = Desk.accounts.orEmpty()
    if (all.size < 2) return
    Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = Gap.edge, vertical = 8.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
        Text("As", color = ink.ink3, style = Type.small)
        all.forEach { a -> Chip(if (all.count { it.name == a.name } > 1) a.user else a.name, a.id == on) { does(a.id) } }
    }
}

@Composable
fun NewPage(e: Entry) {
    var tab by rememberSaveable { mutableIntStateOf(0) }
    var account by rememberSaveable { mutableStateOf(Desk.accounts?.firstOrNull()?.id ?: "") }
    Page("New conversation") {
        Column {
            Tabs(listOf(Tab("A person"), Tab("A group"), Tab("Public rooms")), tab) { tab = it }
            As(account) { account = it }
            when (tab) {
                0 -> Persons(e, account)
                1 -> NewGroup(e, account)
                else -> Public(e, account)
            }
        }
    }
}

@Composable
private fun People(e: Entry, account: String, typed: String, chosen: List<Human> = emptyList(), pick: (Human) -> Unit) {
    var got by remember(account) { mutableStateOf<Pair<List<Human>, String>?>(null) }
    var trouble by remember { mutableStateOf("") }
    LaunchedEffect(account, typed) {
        if (typed.isNotBlank()) delay(350)
        try {
            val v = Lib.ask("people", "account" to account, "typed" to typed)
            got = v.list("all").to<List<Human>>() to v.s("note")
            trouble = ""
        } catch (x: tubcal.core.Trouble) {
            trouble = x.message ?: ""
        }
    }
    Flow(e) {
        item("top") {
            Column {
                Spacer(Modifier.height(1.dp))
                if (trouble.isNotEmpty()) Trouble(trouble, Modifier.padding(Gap.edge))
                else if (got == null) Box(Modifier.fillMaxWidth().padding(top = 40.dp), Alignment.Center) { Breathing() }
                else if (got!!.second.isNotEmpty()) Text(got!!.second, Modifier.padding(horizontal = Gap.edge, vertical = 14.dp), ink.ink3, style = Type.small)
                else if (typed.isBlank()) Kicker("You already write to", Modifier.padding(horizontal = Gap.edge, vertical = 10.dp))
            }
        }
        items(got?.first.orEmpty(), { it.id }) { p -> HumanRow(p, chosen.any { it.id == p.id }) { pick(p) } }
    }
}

@Composable
internal fun HumanRow(p: Human, chosen: Boolean = false, note: String = p.id, does: () -> Unit) = Row(Modifier.fillMaxWidth().press(does = does).padding(horizontal = Gap.edge, vertical = 8.dp), Arrangement.spacedBy(14.dp), Alignment.CenterVertically) {
    Who(p.face, p.id, 42.dp)
    Column(Modifier.weight(1f)) {
        Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(if (p.me) "${p.name} (you)" else p.name, Modifier.weight(1f, fill = false), if (p.ignored) ink.ink3 else ink.ink, style = Type.body, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Sure(p.sure)
        }
        Text(note, color = ink.ink3, style = Type.small, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
    if (p.role.isNotEmpty()) Text(p.role, color = ink.ink3, style = Type.tiny)
    if (chosen) Glyph(R.drawable.ic_check, 18.dp, ink.ink)
}

/** The small shield: you've checked it's really them, or their identity has changed since. */
@Composable
internal fun Sure(sure: String) = when (sure) {
    "yes" -> Glyph(R.drawable.ic_shield_check, 14.dp, ink.moss, label = "Checked")
    "changed" -> Glyph(R.drawable.ic_shield_alert, 14.dp, ink.shu, label = "Their identity has changed")
    else -> {}
}

@Composable
private fun Persons(e: Entry, account: String) = Column {
    var typed by rememberSaveable { mutableStateOf("") }
    var busy by remember { mutableStateOf("") }
    Search(typed, { typed = it }, "A name, or @name:server", Modifier.padding(horizontal = Gap.edge, vertical = 10.dp), open = true)
    if (busy.isNotEmpty()) Box(Modifier.fillMaxWidth().padding(10.dp), Alignment.Center) { Breathing("Opening") }
    People(e, account, typed) { p ->
        if (busy.isNotEmpty()) return@People
        busy = p.id
        writeTo(account, p.id) { busy = "" }
    }
}

/** Opens your conversation with somebody, or starts one. */
internal fun writeTo(account: String, id: String, done: () -> Unit = {}): Unit = Core.scope.launch {
    try {
        val key = Lib.ask("write to", "account" to account, "id" to id).text()
        if (Nav.top.page in setOf("chat-new", "chat-person")) Nav.back()
        Nav.open("chat-talk:$key")
    } finally {
        done()
    }
}.let {}

@Composable
private fun NewGroup(e: Entry, account: String) {
    var name by rememberSaveable { mutableStateOf("") }
    var topic by rememberSaveable { mutableStateOf("") }
    var open by rememberSaveable { mutableStateOf(false) }
    var typed by rememberSaveable { mutableStateOf("") }
    val with = remember(account) { mutableStateListOf<Human>() }
    var busy by remember { mutableStateOf(false) }
    Column {
        Column(Modifier.padding(horizontal = Gap.edge, vertical = 12.dp), Arrangement.spacedBy(10.dp)) {
            Field(name, { name = it }, hint = "What it's called", action = ImeAction.Next)
            Field(topic, { topic = it }, hint = "What it's about, if you like", action = ImeAction.Next)
        }
        Box(Modifier.padding(horizontal = 2.dp)) { Switch("Anyone can find it and join", if (open) "It's listed on your server, and isn't encrypted." else "Only people who are invited. It's encrypted.", open) { open = it } }
        // always there: the people below don't move when the first is chosen
        Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).heightIn(min = 52.dp).padding(horizontal = Gap.edge, vertical = 6.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
            if (with.isEmpty()) Text("Nobody but you so far", color = ink.ink3, style = Type.small)
            with.forEach { p -> Chip(p.name, true, icon = R.drawable.ic_x) { with.remove(p) } }
        }
        Row(Modifier.padding(horizontal = Gap.edge, vertical = 8.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
            Search(typed, { typed = it }, "Who's in it", Modifier.weight(1f))
            Button("Make it", on = name.isNotBlank(), busy = busy, caps = false) {
                busy = true
                Core.scope.launch {
                    try {
                        val key = Lib.ask("make", "account" to account, "name" to name.trim(), "topic" to topic.trim(), "people" to with.map { it.id }, "open" to open).text()
                        Nav.replace("chat-talk:$key")
                    } finally {
                        busy = false
                    }
                }
            }
        }
        People(e, account, typed, with) { p -> if (!with.removeIf { it.id == p.id }) with += p }
    }
}

@Composable
private fun Public(e: Entry, account: String) {
    var typed by rememberSaveable { mutableStateOf("") }
    var server by rememberSaveable { mutableStateOf("") }
    var asked by remember { mutableStateOf("" to "") }
    LaunchedEffect(typed, server) {
        delay(450)
        asked = typed.trim() to server.trim()
    }
    var note by remember { mutableStateOf("") }
    var trouble by remember { mutableStateOf("") }
    val all = remember(account, asked) { mutableStateListOf<Room>() }
    var next by remember(account, asked) { mutableStateOf<String?>("") }
    var busy by remember(account, asked) { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    fun more() {
        val from = next ?: return
        if (busy) return
        busy = true
        scope.launch {
            try {
                // an address goes straight to its room, listed or not
                if (asked.first.startsWith("#") || asked.first.startsWith("!") || asked.first.startsWith("matrix:") || "matrix.to/" in asked.first) {
                    next = null
                    trouble = ""
                    val g = Lib.ask("goes", "to" to asked.first, "from" to "$account|")
                    val address = if (g.s("kind") == "here") g.s("key").substringAfter('|') else g.s("address")
                    note = if (address.isEmpty()) "A room's whole address looks like #room:server." else ""
                    if (address.isNotEmpty()) all += Lib.ask("preview", "account" to account, "address" to address, "via" to g.list("via").texts()).to<Room>()
                    return@launch
                }
                val v = Lib.ask("rooms", "account" to account, "typed" to asked.first, "server" to asked.second, "from" to from)
                all += v.list("all").to<List<Room>>().filter { r -> all.none { it.id == r.id } }
                next = v.s("next").ifEmpty { null }
                note = v.s("note")
                trouble = ""
            } catch (x: tubcal.core.Trouble) {
                trouble = x.message ?: ""
                next = null
            } finally {
                busy = false
            }
        }
    }
    LaunchedEffect(account, asked) { more() }
    Column {
        Column(Modifier.padding(horizontal = Gap.edge, vertical = 10.dp), Arrangement.spacedBy(9.dp)) {
            Search(typed, { typed = it }, "What it's about, or #room:server")
            Field(server, { server = it }, hint = "On another server: example.org", icon = R.drawable.ic_globe, round = true)
        }
        val state = rememberLazyListState()
        More(state) { if (all.isNotEmpty()) more() }
        Flow(e, state = state) {
            item("top") {
                Column {
                    Spacer(Modifier.height(1.dp))
                    if (trouble.isNotEmpty()) Trouble(trouble, Modifier.padding(Gap.edge))
                    else if (note.isNotEmpty()) Text(note, Modifier.padding(horizontal = Gap.edge, vertical = 10.dp), ink.ink3, style = Type.small)
                    else if (all.isEmpty()) Box(Modifier.fillMaxWidth().padding(top = 40.dp), Alignment.Center) { Breathing("Asking the server") }
                }
            }
            items(all, { it.id }) { RoomRow(it, account) }
        }
    }
}

private fun path(account: String, r: Room) = "chat-room:$account\u001f${r.address}\u001f${r.via.joinToString(",")}"

@Composable
private fun RoomRow(r: Room, account: String) = Row(
    Modifier.fillMaxWidth().press { if (r.inside && !r.space) Nav.open("chat-talk:${r.key}") else Nav.open(path(account, r)) }.padding(horizontal = Gap.edge, vertical = 11.dp), Arrangement.spacedBy(14.dp),
) {
    Who(r.face, r.id, 46.dp, tile = true)
    Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
        Title(r.name, lines = 1)
        if (r.note.isNotEmpty()) Text(r.note, color = ink.ink3, style = Type.small, maxLines = 1, overflow = TextOverflow.Ellipsis)
        if (r.topic.isNotEmpty()) Text(r.topic, color = ink.ink2, style = Type.small, maxLines = 2, overflow = TextOverflow.Ellipsis)
    }
    if (r.inside) Text("You're in", color = ink.ink3, style = Type.tiny)
}

/** A room you aren't in: what it is, and the way in. */
@Composable
fun PreviewPage(e: Entry) {
    val (account, address, via) = e.arg.split('\u001f').let { Triple(it[0], it.getOrElse(1) { "" }, it.getOrElse(2) { "" }.split(',').filter(String::isNotEmpty)) }
    val got = e.load { Lib.ask("preview", "account" to account, "address" to address, "via" to via).to<Room>() }
    var busy by remember { mutableStateOf(false) }
    var knocked by remember { mutableStateOf(false) }
    Page("") {
        Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = 30.dp, vertical = 26.dp), Arrangement.spacedBy(12.dp), Alignment.CenterHorizontally) {
            got.trouble?.let { return@Column Trouble(it) { got.again() } }
            val r = got.value ?: return@Column Breathing("Looking")
            Who(r.face, r.id, 92.dp, tile = true)
            Text(r.name, Modifier.padding(top = 6.dp), style = Type.h2, textAlign = TextAlign.Center)
            if (r.note.isNotEmpty()) Text(r.note, color = ink.ink3, style = Type.small, textAlign = TextAlign.Center)
            if (r.topic.isNotEmpty()) Text(r.topic, color = ink.ink2, style = Type.body, textAlign = TextAlign.Center)
            Spacer(Modifier.height(8.dp))
            when {
                r.inside -> Button(if (r.space) "Look inside" else "Open it") { Nav.replace(if (r.space) "chat-inside:${r.key}" else "chat-talk:${r.key}") }
                knocked -> Text("You've asked to be let in. An invitation comes if somebody says yes.", color = ink.ink2, style = Type.body, textAlign = TextAlign.Center)
                r.door == "ask" -> Button("Ask to be let in", busy = busy) {
                    busy = true
                    Core.scope.launch {
                        try {
                            Lib.ask("knock", "account" to account, "address" to r.address, "via" to r.via.ifEmpty { via })
                            knocked = true
                        } finally {
                            busy = false
                        }
                    }
                }
                r.door == "invite" -> Text("Only people who are invited can come in.", color = ink.ink2, style = Type.body, textAlign = TextAlign.Center)
                else -> Button(if (r.space) "Join the space" else "Join", busy = busy) {
                    busy = true
                    Core.scope.launch {
                        try {
                            val key = Lib.ask("join", "account" to account, "address" to r.address, "via" to r.via.ifEmpty { via }).text()
                            Nav.replace(if (r.space) "chat-inside:$key" else "chat-talk:$key")
                        } finally {
                            busy = false
                        }
                    }
                }
            }
            if (!r.inside && !r.space) Text("Everyone in it sees that you came.", color = ink.ink3, style = Type.tiny)
        }
    }
}

/** Every room in a space. */
@Composable
fun InsidePage(e: Entry) {
    val space = Desk.all.spaces.find { it.key == e.arg }
    val got = e.load { Lib.ask("inside", "key" to e.arg).to<List<Room>>() }
    Page(space?.name ?: "Space") {
        got.trouble?.let { return@Page Trouble(it, Modifier.padding(Gap.edge)) { got.again() } }
        val l = got.value ?: return@Page Box(Modifier.fillMaxWidth().padding(top = 60.dp), Alignment.Center) { Breathing("Looking") }
        if (l.isEmpty()) return@Page Empty("Nothing in it yet", "", R.drawable.ic_compass)
        Flow(e) { items(l, { it.id }) { RoomRow(it, e.arg.substringBefore('|')) } }
    }
}

// ── about a conversation ────────────────────────────────────────────────────

/** Plain words, with the web addresses in them to press. */
@Composable
private fun linked(words: String): AnnotatedString {
    val tint = ink.ink
    return remember(words, tint) {
        buildAnnotatedString {
            var at = 0
            Regex("https?://[^\\s<>\"]+[^\\s<>\".,;:!?)']").findAll(words).forEach { m ->
                append(words, at, m.range.first)
                withLink(LinkAnnotation.Clickable(m.value, TextLinkStyles(SpanStyle(tint, textDecoration = TextDecoration.Underline))) { Window.follow(m.value) }) { append(m.value) }
                at = m.range.last + 1
            }
            append(words, at, words.length)
        }
    }
}

private class Crowd(val count: Int, val total: Int, val people: List<Human>)

@Composable
fun AboutPage(e: Entry) {
    val key = e.arg
    val account = key.substringBefore('|')
    val head by produceState<Head?>(null, key, Desk.turn) { value = Lib.ask("head", "key" to key).takeIf { it.has("key") }?.to() }
    val crowd = e.load("people") { Lib.ask("about", "key" to key).let { Crowd(it.int("count"), it.int("total"), it.list("people").to()) } }
    // somebody came in, left, or was let go
    LaunchedEffect(Desk.turn) { if (crowd.value != null) crowd.again() }
    var sheet by remember { mutableStateOf("") }
    val h = head
    val state = rememberLazyListState()
    Column(Modifier.fillMaxSize()) {
        TopBar(h?.name ?: "", scrolled(state, 40.dp, 110.dp))
        if (h == null) return@Column
        Flow(e, state = state) {
            item("top") {
                Column(Modifier.fillMaxWidth().padding(horizontal = 30.dp).padding(top = 10.dp, bottom = 14.dp), Arrangement.spacedBy(7.dp), Alignment.CenterHorizontally) {
                    Who(h.face, h.crest, 92.dp, Modifier.press(does = { if (h.face.isNotEmpty()) look(h.face, h.name) }), tile = !h.direct)
                    Text(h.name, Modifier.padding(top = 8.dp), style = Type.h2, textAlign = TextAlign.Center)
                    val address = h.alias ?: h.other
                    if (address != null) Text(address, Modifier.press(CircleShape, label = "Copy the address") { Window.copy(address) }.padding(horizontal = 10.dp, vertical = 4.dp), ink.ink3, style = Type.small, textAlign = TextAlign.Center)
                    if (h.topic.isNotEmpty()) SelectionContainer { Text(linked(h.topic), color = ink.ink2, style = Type.body, textAlign = TextAlign.Center, maxLines = 12, overflow = TextOverflow.Ellipsis) }
                }
            }
            item("does") {
                Group {
                    Setting(h.lock, h.lock_note, if (h.encrypted) R.drawable.ic_lock else R.drawable.ic_lock_open)
                    if (h.may.encrypt) Setting("Encrypt it", "From then on only the people in it can read what's written. It can't be undone.", R.drawable.ic_shield_check, does = { sheet = "encrypt" })
                    Setting("Notices", rings.first { it.first == h.ring }.second, R.drawable.ic_bell, does = { sheet = "ring" })
                    if (h.may.name && !h.direct) Setting("Name and topic", icon = R.drawable.ic_pencil, does = { sheet = "name" })
                }
            }
            if (h.direct && h.other != null) item("them") {
                Group { Setting("About ${h.name}", "Check it's really them, or ignore them", R.drawable.ic_user, does = { Nav.open("chat-person:$key\u001f${h.other}") }) }
            }
            if (!h.direct) {
                item("people") {
                    Heading("People", note = crowd.value?.let { "${it.count}" } ?: "")
                    if (h.may.invite) Line("Invite somebody", R.drawable.ic_user_plus) { sheet = "invite" }
                    crowd.trouble?.let { Trouble(it, Modifier.padding(horizontal = Gap.edge)) { crowd.again() } }
                }
                items(crowd.value?.people.orEmpty(), { it.id }) { p -> HumanRow(p) { Nav.open("chat-person:$key\u001f${p.id}") } }
                val left = (crowd.value?.total ?: 0) - (crowd.value?.people?.size ?: 0)
                if (left > 0) item("left") { Text("and $left more", Modifier.padding(horizontal = Gap.edge, vertical = 12.dp), ink.ink3, style = Type.small) }
            }
            item("leave") { Line("Leave", R.drawable.ic_log_out, modifier = Modifier.padding(top = 14.dp), danger = true) { sheet = "leave" } }
        }
        val away = { sheet = "" }
        when (sheet) {
            "ring" -> Sheet(away) { close ->
                SheetTitle("Tell me about", h.name)
                rings.forEach { (k, n) -> Line(n, chosen = h.ring == k) { close { Desk.act("ring", "key" to key, "how" to k) { Desk.changed() } } } }
            }
            "leave" -> Sure("Leave ${h.name}?", if (h.direct) "The conversation goes from your list on every device. They see that you left." else "To come back you may need an invitation.", "Leave", away) {
                Desk.act("leave", "key" to key) { while (Nav.top.page in setOf("chat-about", "chat-talk") && Nav.top.arg == key) Nav.back() }
            }
            "encrypt" -> Sure("Encrypt it?", "Only the people in it can read what's written from now on. What was written before stays as it is. This can't be undone.", "Encrypt", away, danger = false) { Desk.act("encrypt", "key" to key) { Desk.changed() } }
            "name" -> Sheet(away) { close ->
                var name by remember { mutableStateOf(h.name) }
                var topic by remember { mutableStateOf(h.topic) }
                SheetTitle("Name and topic", note = "Everyone in it sees the change.")
                Column(Modifier.padding(horizontal = Gap.edge), Arrangement.spacedBy(10.dp)) {
                    Field(name, { name = it }, hint = "Name")
                    Field(topic, { topic = it }, hint = "Topic", lines = 3)
                    Button("Save", Modifier.fillMaxWidth(), on = name.isNotBlank()) { close { Desk.act("rename", "key" to key, "name" to name.trim(), "topic" to topic.trim()) { Desk.changed() } } }
                }
            }
            "invite" -> InviteSheet(e, key, account, crowd.value?.people.orEmpty().map { it.id }.toSet(), away) { crowd.again() }
        }
    }
}

@Composable
private fun InviteSheet(e: Entry, key: String, account: String, inside: kotlin.collections.Set<String>, away: () -> Unit, then: () -> Unit) = Sheet(away, scroll = false) { close ->
    var typed by remember { mutableStateOf("") }
    val with = remember { mutableStateListOf<Human>() }
    SheetTitle("Invite somebody")
    Row(Modifier.padding(horizontal = Gap.edge), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
        Search(typed, { typed = it }, "A name, or @name:server", Modifier.weight(1f))
        Button("Invite", on = with.isNotEmpty(), caps = false) {
            close {
                Desk.act("invite", "key" to key, "people" to with.map { it.id }) {
                    Say.it(if (with.size == 1) "${with[0].name} is invited" else "${with.size} people are invited")
                    then()
                }
            }
        }
    }
    if (with.isNotEmpty()) Row(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = Gap.edge, vertical = 10.dp), Arrangement.spacedBy(8.dp)) { with.forEach { p -> Chip(p.name, true, icon = R.drawable.ic_x) { with.remove(p) } } }
    Box(Modifier.height(380.dp)) { People(e, account, typed, with) { p -> if (p.id in inside) Say.it("${p.name} is in it already") else if (!with.removeIf { it.id == p.id }) with += p } }
}

/** A picture on its own, over the window. */
internal fun look(url: String, words: String) = Viewer.show(listOf(Shot(Art(url), words, name = words) { Drawn.bytes(url) }))

// ── somebody ────────────────────────────────────────────────────────────────

@Composable
fun PersonPage(e: Entry) {
    val key = e.arg.substringBefore('\u001f')
    val id = e.arg.substringAfter('\u001f')
    val account = key.substringBefore('|')
    val got = e.load { Lib.ask("person", "key" to key, "id" to id).to<Human>() }
    var sheet by remember { mutableStateOf("") }
    // a check that ended may have changed what's known of them
    LaunchedEffect(Desk.check == null) { if (got.value != null) got.again() }
    Page("") {
        got.trouble?.let { return@Page Trouble(it, Modifier.padding(Gap.edge)) { got.again() } }
        val p = got.value ?: return@Page Box(Modifier.fillMaxWidth().padding(top = 80.dp), Alignment.Center) { Breathing("Looking") }
        Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState())) {
            Column(Modifier.fillMaxWidth().padding(horizontal = 30.dp, vertical = 12.dp), Arrangement.spacedBy(7.dp), Alignment.CenterHorizontally) {
                Who(p.face, p.id, 104.dp, Modifier.press(CircleShape) { if (p.face.isNotEmpty()) look(p.face, p.name) })
                Row(Modifier.padding(top = 10.dp), Arrangement.spacedBy(9.dp), Alignment.CenterVertically) {
                    Text(p.name, Modifier.weight(1f, fill = false), style = Type.h2, textAlign = TextAlign.Center)
                    Sure(p.sure)
                }
                Text(p.id, Modifier.press(CircleShape, label = "Copy the address") { Window.copy(p.id) }.padding(horizontal = 10.dp, vertical = 4.dp), ink.ink3, style = Type.small, textAlign = TextAlign.Center)
                if (p.role.isNotEmpty()) Pill(p.role, tint = ink.ink2, fill = ink.soft)
                if (p.note.isNotEmpty()) Text(p.note, Modifier.padding(top = 6.dp), if (p.sure == "changed") ink.shu else ink.ink2, style = Type.small, textAlign = TextAlign.Center)
            }
            if (p.me) return@Column
            Group {
                if (!p.here) Setting("Write to them", icon = R.drawable.ic_message_square, does = { writeTo(account, p.id) })
                if (p.sure != "yes") Setting("Check it's really them", "You both compare seven small pictures.", R.drawable.ic_shield_check, does = { Desk.act("check person", "account" to account, "id" to p.id) })
                if (p.sure == "changed") Setting("Go on without checking", "You accept their new identity as it is.", R.drawable.ic_check, does = { Desk.act("go on", "account" to account, "id" to p.id) { got.again() } })
                Setting(if (p.ignored) "Stop ignoring them" else "Ignore them", if (p.ignored) "Their messages are hidden now." else "You see nothing they write, anywhere. They aren't told.", if (p.ignored) R.drawable.ic_eye else R.drawable.ic_eye_off, does = {
                    if (p.ignored) Desk.act("ignore", "account" to account, "id" to p.id, "on" to false) { got.again() } else sheet = "ignore"
                })
                if (p.may_remove) Setting(if (p.role == "Invited") "Take the invitation back" else "Remove them from the room", icon = R.drawable.ic_log_out, does = { sheet = "out" })
            }
            Spacer(Modifier.height(24.dp))
        }
        when (sheet) {
            "ignore" -> Sure("Ignore ${p.name}?", "You see nothing they write, in any room. They aren't told, and you can take it back here.", "Ignore", { sheet = "" }) { Desk.act("ignore", "account" to account, "id" to p.id, "on" to true) { got.again() } }
            "out" -> Sure(
                if (p.role == "Invited") "Take back the invitation of ${p.name}?" else "Remove ${p.name}?",
                "Everyone in the room sees that you did. They can come ${if (p.role == "Invited") "in" else "back"} if they're invited${if (p.role == "Invited") " again" else ""}, or if the room is open.",
                if (p.role == "Invited") "Take it back" else "Remove", { sheet = "" }) { Desk.act("put out", "key" to key, "id" to p.id) { Nav.back() } }
        }
    }
}

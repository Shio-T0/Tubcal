package tubcal.anime

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonObject
import tubcal.R
import tubcal.anilist.AniList
import tubcal.anilist.Invitation
import tubcal.core.*
import tubcal.ui.*
import tubcal.ui.Trouble

/** Somebody on AniList. */
class Person(val raw: JsonObject) {
    val id = raw.i("id") ?: 0
    val name = raw.s("name")
    val face = raw.s("avatar")
    val tint = shade(raw.s("color"))
    val me get() = id > 0 && id == AniList.me?.id
}

/** The colour of a profile, by AniList's names, calmed to go with the paper. */
internal fun shade(name: String): Color? = when (name) {
    "blue" -> Color(0xFF5A7FA8)
    "purple" -> Color(0xFF866FA8)
    "pink" -> Color(0xFFB0728E)
    "orange" -> Color(0xFFC08458)
    "red" -> Color(0xFFB05C52)
    "green" -> Color(0xFF6C8F62)
    "gray" -> Color(0xFF8A8680)
    else -> if (name.startsWith("#")) colour(name) else null
}

/** What someone wrote, read by the desktop's own reader of AniList's markup. */
class Said(val md: String, val pictures: List<String>, val spoilers: Boolean, val cut: Boolean)

private suspend fun said(l: List<JsonObject>, limit: Int = 0, shown: Boolean = false): List<Said> =
    Lib.ask("posts", "posts" to l.map { of("html" to it.s("comment").ifEmpty { it.s("text").ifEmpty { it.s("body") } }, "shown" to shown, "limit" to limit, "tint" to "") }).asList.objs().map { Said(it.s("md"), it.list("pictures").texts(), it.b("spoilers"), it.b("cut")) }

class Post(val raw: JsonObject, val said: Said) {
    val id = raw.i("id") ?: 0
    val who = Person(raw.obj("user"))
    val media = raw.obj("media").takeIf { it.isNotEmpty() }?.let(::Media)
    val list = raw.s("kind") == "ListActivity"
    val action = raw.s("status").trim().lowercase().let { a -> raw.s("progress").trim().let { p -> if (p.isEmpty()) a else "${if ('-' in p) a.replace("episode", "episodes") else a} $p of" } }
    var likes by mutableIntStateOf(raw.int("likes"))
    var liked by mutableStateOf(raw.b("liked"))
    var replies by mutableIntStateOf(raw.int("replies"))
}

class Reply(val raw: JsonObject, val said: Said, val depth: Int, val to: String) {
    val id = raw.i("id") ?: 0
    val who = Person(raw.obj("user"))
    var likes by mutableIntStateOf(raw.int("likes"))
    var liked by mutableStateOf(raw.b("liked"))
}

class Thread(val raw: JsonObject) {
    val id = raw.i("id") ?: 0
    val title = raw.s("title").trim()
    val who = Person(raw.obj("user"))
    val media = raw.obj("media").takeIf { it.isNotEmpty() }?.let(::Media)
    val shelf = raw.list("categories").objs().joinToString(" · ") { when (val n = it.s("name")) { "Release Discussion" -> "Episodes"; "Recommendations" -> "What to watch"; "Site Announcements" -> "From AniList"; else -> n } }
    val last = raw.obj("reply_user").s("name").let { if (it.isEmpty()) "Started by ${who.name} ${Fmt.ago(raw.i("created_at") ?: 0)}" else "$it replied ${Fmt.ago(raw.i("replied_at") ?: 0)}" }
}

internal fun threads(scope: CoroutineScope, vararg q: Pair<String, Any?>) = paged(scope, "/anime/threads", *q, key = Thread::id, make = ::Thread)

internal fun postsOf(scope: CoroutineScope, vararg q: Pair<String, Any?>) = Pages<Post>(scope, Post::id) { after ->
    val page = after as? Int ?: 1
    val v = AniList.get("/anime/activity", *q, "page" to page)
    val l = v.list("items").objs()
    l.zip(said(l, 420)).map { (a, s) -> Post(a, s) } to if (v.b("has_next")) page + 1 else null
}

/** One more like, or one less, here at once. */
private fun like(kind: String, id: Long, now: Boolean, back: () -> Unit) = Core.scope.launch {
    if (!AniList.connected) {
        back()
        return@launch Say.offer("Liking needs your AniList account", "Connect") { Nav.open("anilist") }
    }
    try {
        AniList.post("/anime/like", "id" to id, "type" to kind)
    } catch (e: Exception) {
        back()
        Say.failed(e)
    }
}.let {}

// ── the tab ─────────────────────────────────────────────────────────────────

private val shelves = listOf("" to "All of it", "1" to "Anime", "5" to "Episodes", "15" to "What to watch", "16" to "Games and meetups", "7" to "Anything else", "13" to "From AniList", "mine" to "Ones you follow")

@Composable
internal fun SocialTab(e: Entry) {
    val signed = AniList.connected
    var side by rememberSaveable { mutableStateOf("") }
    val wanted = Shelves.side
    LaunchedEffect(wanted) {
        side = wanted ?: return@LaunchedEffect
        Shelves.side = null
    }
    val on = side.ifEmpty { if (signed) "circle" else "everyone" }
    var shelf by rememberSaveable { mutableStateOf("") }
    var kind by rememberSaveable { mutableStateOf("") }
    val about = if (signed) AniList.me?.id?.let { id -> e.load("social $id") { AniList.get("/anime/social/$id").asObj } }?.value else null
    val state = rememberLazyListState()
    val head: LazyListScope.() -> Unit = {
        if (signed) item("me") {
            Row(Modifier.fillMaxWidth().padding(horizontal = Gap.edge).padding(top = 14.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
                val me = AniList.me
                Row(Modifier.weight(1f).press(CircleShape) { me?.let { Nav.open("user:${it.name}") } }, Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
                    Face(me?.face, me?.name ?: "", 42.dp, ring = shade(me?.all?.s("profile_color") ?: ""))
                    Column {
                        Text(me?.name ?: "", style = Type.strong)
                        Text(if (about == null) "Your profile" else "${Fmt.count(about.i("followers_count") ?: 0)} followers", color = ink.ink3, style = Type.tiny)
                    }
                }
                Box {
                    RoundButton(R.drawable.ic_inbox, "Inbox", kind = Kind.Line) { Nav.open("anime-inbox") }
                    if ((about?.int("unread") ?: 0) > 0) Dot(modifier = Modifier.align(Alignment.TopEnd).padding(3.dp), size = 9.dp)
                }
                RoundButton(R.drawable.ic_users, "People you follow", kind = Kind.Line) { AniList.me?.let { Nav.open("anime-people:${it.id}/following") } }
                RoundButton(R.drawable.ic_square_pen, "Write", kind = Kind.Paper) { Nav.open("anime-write:status") }
            }
        }
        val circle = about?.list("circle")?.objs().orEmpty()
        if (circle.isNotEmpty()) item("circle") {
            Row(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = Gap.edge).padding(top = 18.dp), Arrangement.spacedBy(14.dp)) {
                circle.map(::Person).forEach { p ->
                    Column(Modifier.width(56.dp).press(Sleeve) { Nav.open("user:${p.name}") }, Arrangement.spacedBy(5.dp), Alignment.CenterHorizontally) {
                        Face(p.face, p.name, 50.dp, ring = p.tint)
                        Text(p.name, color = ink.ink2, style = Type.tiny, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                }
            }
        }
        item("sides") {
            Row(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = Gap.edge).padding(top = 16.dp, bottom = 6.dp), Arrangement.spacedBy(8.dp)) {
                if (signed) Chip("People you follow", on == "circle") { side = "circle" }
                Chip("Everyone", on == "everyone") { side = "everyone" }
                Chip("Forum", on == "forum") { side = "forum" }
            }
        }
    }
    if (on == "forum") {
        val p = e.keep("forum $shelf") { threads(it, "sort" to "active", "category" to shelf.takeIf { s -> s != "mine" }, "subscribed" to if (shelf == "mine") 1 else null) }
        More(state) { p.more() }
        Flow(null, state = state, busy = p.busy, again = { AniList.scopeForget { p.again() } }) {
            head()
            item("shelves") { Row(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = Gap.edge).padding(bottom = 4.dp), Arrangement.spacedBy(16.dp)) {
                shelves.filter { signed || it.first != "mine" }.forEach { (k, name) -> Text(name, Modifier.press { shelf = k }.padding(vertical = 10.dp), if (k == shelf) ink.ink else ink.ink3, style = Type.small.copy(fontWeight = if (k == shelf) FontWeight.W700 else FontWeight.W500)) }
            } }
            items(p.items, { "t${it.id}" }) { ThreadRow(it) }
            item(if (p.items.isEmpty()) "wait" else "end") { Foot(p, Modifier.padding(horizontal = Gap.edge), "Nothing here yet.") }
        }
    } else {
        val asked = kind.ifEmpty { if (on == "everyone") "talk" else "" }
        val p = e.keep("posts $on $asked") { postsOf(it, "following" to if (on == "circle") 1 else null, "kind" to asked) }
        More(state) { p.more() }
        Flow(null, state = state, busy = p.busy, again = { AniList.scopeForget { p.again() } }) {
            head()
            item("kinds") { Row(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = Gap.edge).padding(bottom = 4.dp), Arrangement.spacedBy(16.dp)) {
                listOf("" to "Everything", "text" to "Posts", "list" to "What they're watching").forEach { (k, name) -> Text(name, Modifier.press { kind = k }.padding(vertical = 10.dp), if (k == kind) ink.ink else ink.ink3, style = Type.small.copy(fontWeight = if (k == kind) FontWeight.W700 else FontWeight.W500)) }
            } }
            items(p.items, { "p${it.id}" }) { PostRow(it) }
            item(if (p.items.isEmpty()) "wait" else "end") { Foot(p, Modifier.padding(horizontal = Gap.edge), if (on == "circle") "Nobody you follow has posted." else "Nothing here yet.") }
            if (AniList.known && !signed && p.items.isNotEmpty()) item("in") { Invitation("Post, reply and follow people with your AniList account.", Modifier.padding(Gap.edge)) }
        }
    }
}

/** Asks AniList itself the next time, then does it. */
internal fun AniList.scopeForget(then: () -> Unit) = Core.scope.launch {
    forget()
    then()
}.let {}

// ── a post, a thread, a person, on a line ───────────────────────────────────

@Composable
internal fun PostRow(p: Post, open: Boolean = true) = Column(Modifier.fillMaxWidth().then(if (open) Modifier.press { Nav.open("anime-activity:${p.id}") } else Modifier).padding(horizontal = Gap.edge).padding(top = 16.dp), Arrangement.spacedBy(10.dp)) {
    Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        Face(p.who.face, p.who.name, 38.dp, Modifier.press(CircleShape, label = p.who.name) { Nav.open("user:${p.who.name}") }, p.who.tint)
        Column(Modifier.weight(1f), Arrangement.spacedBy(3.dp)) {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(p.who.name + p.raw.obj("recipient").s("name").let { if (it.isEmpty()) "" else " to $it" }, Modifier.weight(1f, false), style = Type.small.copy(fontWeight = FontWeight.W700), maxLines = 1, overflow = TextOverflow.Ellipsis)
                Text(Fmt.ago(p.raw.i("created_at") ?: 0), color = ink.ink3, style = Type.small)
            }
            if (p.list && p.media != null) {
                Text(p.action.replaceFirstChar(Char::uppercase), color = ink.ink2, style = Type.small)
                Title(p.media.title, modifier = Modifier.press { Nav.open("title:${p.media.id}") })
            } else if (p.said.md.isNotBlank()) MarkedText(p.said.md, Type.body, lines = if (open) 12 else Int.MAX_VALUE)
        }
        if (p.list && p.media != null) Picture(p.media.cover, Modifier.width(44.dp).aspectRatio(0.7f).press(Sleeve, label = p.media.title) { Nav.open("title:${p.media.id}") }, Sleeve)
    }
    if (p.said.pictures.isNotEmpty()) Shots(p.said.pictures, Modifier.padding(start = 50.dp), if (open) 1 else 12)
    if (open && (p.said.cut || p.said.spoilers)) Text(if (p.said.spoilers) "Some of it is hidden. Open it to read the rest." else "Read the rest", Modifier.padding(start = 50.dp), ink.ink3, style = Type.small)
    Row(Modifier.padding(start = 40.dp), verticalAlignment = Alignment.CenterVertically) {
        Heart(p.likes, p.liked) {
            p.liked = !p.liked
            p.likes += if (p.liked) 1 else -1
            like("ACTIVITY", p.id, p.liked) { p.liked = !p.liked; p.likes += if (p.liked) 1 else -1 }
        }
        Button(if (p.replies > 0) "${p.replies}" else "Reply", kind = Kind.Quiet, small = true, icon = R.drawable.ic_message_square) { if (open) Nav.open("anime-activity:${p.id}") else Nav.open("anime-write:reply:${p.id}") }
    }
    if (open) Rule()
}

@Composable
private fun Heart(n: Int, on: Boolean, does: () -> Unit) = Row(Modifier.height(38.dp).press(CircleShape, label = if (on) "Take your like back" else "Like", does = does).padding(horizontal = 11.dp), Arrangement.spacedBy(7.dp), Alignment.CenterVertically) {
    Glyph(if (on) R.drawable.ic_heart_fill else R.drawable.ic_heart, 16.dp, if (on) ink.shu else ink.ink2)
    if (n > 0) Text("$n", color = ink.ink2, style = Type.small.copy(fontWeight = FontWeight.W600))
}

/** The pictures of a post: as wide as the words, and all of them when pressed. */
@Composable
private fun Shots(l: List<String>, modifier: Modifier, most: Int) = Column(modifier, Arrangement.spacedBy(8.dp)) {
    l.take(most).forEachIndexed { i, u ->
        var there by remember(u) { mutableStateOf(true) }
        if (there) Box {
            coil3.compose.AsyncImage(u, "Picture", Modifier.heightIn(max = 340.dp).fillMaxWidth().background(ink.sunken, Sleeve).press(Sleeve) { Viewer.show(l.map { Shot(it) }, i) }, contentScale = androidx.compose.ui.layout.ContentScale.Fit, onError = { there = false })
            if (i == most - 1 && l.size > most) Box(Modifier.align(Alignment.BottomEnd).padding(8.dp).background(Color(0xB3000000), CircleShape).padding(horizontal = 10.dp, vertical = 4.dp)) { Text("${l.size - most} more", color = Color.White, style = Type.tiny) }
        }
    }
}

@Composable
internal fun ThreadRow(t: Thread, tagged: Boolean = true) = Column(Modifier.fillMaxWidth().press { Nav.open("anime-thread:${t.id}") }.padding(horizontal = Gap.edge).padding(top = 14.dp)) {
    Row(horizontalArrangement = Arrangement.spacedBy(14.dp)) {
        Column(Modifier.weight(1f), Arrangement.spacedBy(5.dp)) {
            if (tagged) Kicker(listOf(t.shelf, t.media?.title ?: "").filter { it.isNotEmpty() }.joinToString("  ·  "))
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                if (t.raw.b("sticky")) Glyph(R.drawable.ic_pin, 14.dp, ink.ink3, Modifier.padding(top = 4.dp), "Kept on top")
                if (t.raw.b("locked")) Glyph(R.drawable.ic_lock, 14.dp, ink.ink3, Modifier.padding(top = 4.dp), "Closed")
                Title(t.title, lines = 3)
            }
            Text(listOf(t.last, if (t.raw.int("replies") > 0) Fmt.many(t.raw.i("replies") ?: 0, "reply", "replies") else "").filter { it.isNotEmpty() }.joinToString(" · "), color = ink.ink3, style = Type.small, maxLines = 2)
        }
        if (tagged && t.media != null) Picture(t.media.cover, Modifier.width(44.dp).aspectRatio(0.7f), Sleeve)
    }
    Rule(Modifier.padding(top = 14.dp))
}

@Composable
internal fun Someone(p: Person, note: String? = null) = Row(Modifier.fillMaxWidth().press { Nav.open("user:${p.name}") }.padding(horizontal = Gap.edge, vertical = 10.dp), Arrangement.spacedBy(14.dp), Alignment.CenterVertically) {
    Face(p.face, p.name, 44.dp, ring = p.tint)
    Column(Modifier.weight(1f)) {
        Text(p.name, style = Type.strong, maxLines = 1)
        val n = p.raw.obj("stats").i("count") ?: 0
        val words = note ?: listOf(if (n > 0) "${Fmt.grouped(n)} titles" else "", if (p.raw.b("is_follower")) "follows you" else "").filter { it.isNotEmpty() }.joinToString(" · ")
        if (words.isNotEmpty()) Text(words, color = ink.ink3, style = Type.small)
    }
    if (!p.me && AniList.connected && p.raw.has("is_following")) Follow(p)
}

@Composable
internal fun Follow(p: Person, small: Boolean = true) {
    var on by remember(p.id) { mutableStateOf(p.raw.b("is_following")) }
    Button(if (on) "Following" else "Follow", kind = if (on) Kind.Soft else Kind.Line, small = small, caps = false) {
        on = !on
        Core.scope.launch {
            try {
                AniList.post("/anime/follow", "user_id" to p.id)
                AniList.forget()
                Say.it(if (on) "You follow ${p.name}" else "You don't follow ${p.name} any more")
            } catch (e: Exception) {
                on = !on
                Say.failed(e)
            }
        }
    }
}

// ── one post, one thread ────────────────────────────────────────────────────

/** The comments of a thread, with the answers to each laid under it. */
private suspend fun flat(l: List<JsonObject>): List<Reply> {
    val rows = ArrayList<Triple<JsonObject, Int, String>>()
    fun lay(c: JsonObject, depth: Int, to: String) {
        rows += Triple(c, depth, to)
        c.list("children").objs().forEach { lay(it, depth + 1, c.obj("user").s("name")) }
    }
    l.forEach { lay(it, 0, "") }
    return rows.map { it.first }.let { said(it) }.zip(rows).map { (s, r) -> Reply(r.first, s, r.second, r.third) }
}

/** What was sent from the writing page, for the page that waits for it. */
internal object Sent {
    var turn by mutableIntStateOf(0)
}

@Composable
private fun ReplyRow(r: Reply, op: Long, kind: String, answer: (() -> Unit)?) {
    val rule = ink.rule
    val deep = r.depth.coerceAtMost(5)
    var shown by remember(r.id) { mutableStateOf<Said?>(null) }
    val scope = rememberCoroutineScope()
    Column(Modifier.fillMaxWidth().drawBehind { for (i in 1..deep) drawLine(rule, Offset((Gap.edge + 14.dp * (i - 1) + 5.dp).toPx(), 0f), Offset((Gap.edge + 14.dp * (i - 1) + 5.dp).toPx(), size.height), 1.dp.toPx()) }.padding(start = Gap.edge + 14.dp * deep, end = Gap.edge).padding(top = 14.dp), Arrangement.spacedBy(6.dp)) {
        Row(Modifier.press { Nav.open("user:${r.who.name}") }, Arrangement.spacedBy(9.dp), Alignment.CenterVertically) {
            Face(r.who.face, r.who.name, 26.dp, ring = r.who.tint)
            Text(r.who.name, style = Type.small.copy(fontWeight = FontWeight.W700), maxLines = 1)
            if (r.who.id == op) Pill("Started it", tint = ink.mist, fill = ink.sunken)
            Text(Fmt.ago(r.raw.i("created_at") ?: 0) + if (r.depth > 5) ", to ${r.to}" else "", color = ink.ink3, style = Type.tiny, maxLines = 1)
        }
        val s = shown ?: r.said
        if (s.md.isNotBlank()) MarkedText(s.md, Type.body)
        if (s.pictures.isNotEmpty()) Shots(s.pictures, Modifier, 8)
        Row(Modifier.offset(x = (-11).dp), verticalAlignment = Alignment.CenterVertically) {
            Heart(r.likes, r.liked) {
                r.liked = !r.liked
                r.likes += if (r.liked) 1 else -1
                like(kind, r.id, r.liked) { r.liked = !r.liked; r.likes += if (r.liked) 1 else -1 }
            }
            if (answer != null) Button("Reply", kind = Kind.Quiet, small = true, does = answer)
            if (r.said.spoilers && shown == null) Button("Show spoilers", kind = Kind.Quiet, small = true, icon = R.drawable.ic_eye) { scope.launch { shown = said(listOf(r.raw), shown = true).firstOrNull() } }
        }
    }
}

@Composable
fun ThreadPage(e: Entry) {
    val l = e.load { AniList.get("/anime/thread/${e.arg}", "page" to 1).asObj.let { v -> Triple(Thread(v.obj("thread")), said(listOf(v.obj("thread"))).first(), v) } }
    var shown by remember { mutableStateOf<Said?>(null) }
    val scope = rememberCoroutineScope()
    val p = e.keep("comments") { Pages<Reply>(it, Reply::id) { after ->
        val page = after as? Int ?: 1
        val v = AniList.get("/anime/thread/${e.arg}", "page" to page)
        flat(v.list("comments").objs()) to if (v.b("has_next")) page + 1 else null
    } }
    val turn = remember { Sent.turn }
    LaunchedEffect(Sent.turn) { if (Sent.turn != turn) p.again() }
    val state = rememberLazyListState()
    More(state) { p.more() }
    val t = l.value?.first
    Page("Forum", actions = {
        if (t != null && AniList.connected) {
            var on by remember(t) { mutableStateOf(t.raw.b("subscribed")) }
            RoundButton(R.drawable.ic_bell, if (on) "Stop following it" else "Follow it", lit = on) {
                on = !on
                Core.scope.launch {
                    try {
                        AniList.post("/anime/thread/${t.id}/subscribe", "subscribe" to on)
                        Say.it(if (on) "New replies come to your inbox" else "You don't follow it any more")
                    } catch (x: Exception) {
                        on = !on
                        Say.failed(x)
                    }
                }
            }
        }
        if (t != null) RoundButton(R.drawable.ic_share, "Share") { Window.share(t.raw.s("site_url").ifEmpty { "https://anilist.co/forum/thread/${t.id}" }, t.title) }
    }) {
        if (t == null) return@Page Await(l)
        Column {
            Flow(null, Modifier.weight(1f), state, busy = p.busy, again = { AniList.scopeForget { l.again(); p.again() } }) {
                item("top") {
                    Column(Modifier.padding(horizontal = Gap.edge).padding(top = 18.dp), Arrangement.spacedBy(12.dp)) {
                        if (t.shelf.isNotEmpty()) Kicker(t.shelf)
                        Text(t.title, style = Type.h2)
                        Row(Modifier.press { Nav.open("user:${t.who.name}") }, Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
                            Face(t.who.face, t.who.name, 32.dp, ring = t.who.tint)
                            Column {
                                Text(t.who.name, style = Type.small.copy(fontWeight = FontWeight.W700))
                                Text("${Fmt.ago(t.raw.i("created_at") ?: 0)} · read ${Fmt.count(t.raw.i("views") ?: 0)} times", color = ink.ink3, style = Type.tiny)
                            }
                        }
                        if (t.media != null) Row(Modifier.fillMaxWidth().border(1.dp, ink.rule, RoundedCornerShape(Round.m)).press(RoundedCornerShape(Round.m)) { Nav.open("title:${t.media.id}") }.padding(10.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
                            Picture(t.media.cover, Modifier.width(36.dp).aspectRatio(0.7f), Sleeve)
                            Title(t.media.title, modifier = Modifier.weight(1f))
                            Glyph(R.drawable.ic_chevron_right, 16.dp, ink.ink3)
                        }
                        val s = shown ?: l.value!!.second
                        if (s.md.isNotBlank()) MarkedText(s.md, Type.reading.copy(fontSize = 16.5.sp, lineHeight = 26.sp))
                        if (s.pictures.isNotEmpty()) Shots(s.pictures, Modifier, 12)
                        if (l.value!!.second.spoilers && shown == null) Button("Show spoilers", kind = Kind.Line, small = true, icon = R.drawable.ic_eye) { scope.launch { shown = said(listOf(t.raw), shown = true).firstOrNull() } }
                        var likes by remember(t) { mutableIntStateOf(t.raw.int("likes")) }
                        var liked by remember(t) { mutableStateOf(t.raw.b("liked")) }
                        Row(Modifier.offset(x = (-11).dp), verticalAlignment = Alignment.CenterVertically) {
                            Heart(likes, liked) {
                                liked = !liked
                                likes += if (liked) 1 else -1
                                like("THREAD", t.id, liked) { liked = !liked; likes += if (liked) 1 else -1 }
                            }
                            Text(Fmt.many(t.raw.i("replies") ?: 0, "reply", "replies"), color = ink.ink3, style = Type.small)
                        }
                        Rule()
                    }
                }
                items(p.items, { "r${it.id}" }) { r -> ReplyRow(r, t.who.id, "THREAD_COMMENT", if (t.raw.b("locked") || !AniList.connected) null else ({ Nav.open("anime-write:comment:${t.id}:${r.id}:${r.who.name}") })) }
                item(if (p.items.isEmpty()) "wait" else "end") { Foot(p, Modifier.padding(horizontal = Gap.edge), "Nobody has replied yet.") }
            }
            if (AniList.connected && !t.raw.b("locked")) Answer("Write a reply") { Nav.open("anime-write:comment:${t.id}") }
        }
    }
}

/** Where a reply begins: at the foot, by the thumb. */
@Composable
private fun Answer(words: String, does: () -> Unit) = Column(Modifier.background(ink.bg)) {
    Rule()
    Row(Modifier.fillMaxWidth().padding(horizontal = Gap.edge, vertical = 10.dp).height(46.dp).background(ink.sunken, CircleShape).border(1.dp, ink.rule, CircleShape).press(CircleShape, does = does).padding(horizontal = 18.dp), verticalAlignment = Alignment.CenterVertically) { Text(words, color = ink.ink3, style = Type.body) }
}

@Composable
fun ActivityPage(e: Entry) {
    val l = e.load { AniList.get("/anime/activity/${e.arg}").asObj.let { v -> Post(v, said(listOf(v), shown = false).first()) to if (v.has("text")) said(listOf(v), shown = true).first() else null } }
    var all by remember { mutableStateOf(false) }
    val replies = e.load("replies") { AniList.get("/anime/activity/${e.arg}/replies").let { v -> (v.list("items").ifEmpty { v.asList }).objs() }.let { flat(it) } }
    val turn = remember { Sent.turn }
    LaunchedEffect(Sent.turn) { if (Sent.turn != turn) replies.again() }
    Page("Post", actions = { RoundButton(R.drawable.ic_share, "Share") { Window.share("https://anilist.co/activity/${e.arg}", "") } }) {
        val p = l.value?.first ?: return@Page Await(l)
        Column {
            Flow(null, Modifier.weight(1f), busy = replies.busy, again = { AniList.scopeForget { l.again(); replies.again() } }) {
                item("post") { PostRow(if (all && l.value?.second != null) remember(p) { Post(p.raw, l.value!!.second!!) } else p, open = false) }
                if (p.said.spoilers && !all) item("sp") { Button("Show spoilers", Modifier.padding(horizontal = Gap.edge, vertical = 6.dp), kind = Kind.Line, small = true, icon = R.drawable.ic_eye) { all = true } }
                item("rule") { Rule(Modifier.padding(horizontal = Gap.edge).padding(top = 8.dp)) }
                items(replies.value.orEmpty(), { "r${it.id}" }) { ReplyRow(it, p.who.id, "ACTIVITY_REPLY", null) }
                if (replies.value == null) item("wait") { Await(replies, "") }
                else if (replies.value!!.isEmpty()) item("none") { Text(if (p.replies > 0) "AniList counts ${Fmt.many(p.replies, "reply", "replies")} but didn't send ${if (p.replies == 1) "it" else "them"}." else "No replies yet.", Modifier.padding(horizontal = Gap.edge, vertical = 14.dp), color = ink.ink3, style = Type.small) }
            }
            if (AniList.connected) Answer("Reply to ${p.who.name}") { Nav.open("anime-write:reply:${p.id}") }
        }
    }
}

// ── the inbox, and people ───────────────────────────────────────────────────

private val groups = listOf("" to "Everything", "airing" to "Episodes", "activity" to "Your posts", "forum" to "Forum", "follows" to "Followers", "media" to "Titles")

@Composable
fun InboxPage(e: Entry) {
    var group by rememberSaveable { mutableStateOf("") }
    // AniList marks everything as read as soon as it's all asked for
    val p = e.keep("inbox $group") { paged(it, "/anime/notifications", "group" to group, "reset" to if (group.isEmpty() && !Prefs.private) 1 else null, key = { x -> x.s("id") }) { x -> x } }
    val fresh = e.load("fresh") { AniList.get("/anime/notifications/count").int("unread") }.value ?: 0
    val state = rememberLazyListState()
    More(state) { p.more() }
    Page("Inbox") {
        Column {
            Row(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = Gap.edge, vertical = 11.dp), Arrangement.spacedBy(8.dp)) { groups.forEach { (k, name) -> Chip(name, k == group) { group = k } } }
            Rule()
            Flow(null, state = state, busy = p.busy, again = { AniList.scopeForget { p.again() } }) {
                items(p.items.size, { "n${p.items[it].s("id")}" }) { i ->
                    val n = p.items[i]
                    val m = n.obj("media").takeIf { it.isNotEmpty() }?.let(::Media)
                    val who = n.obj("user").takeIf { it.isNotEmpty() }?.let(::Person)
                    val at = n.i("created_at") ?: 0
                    if (i == 0 || Fmt.day(p.items[i - 1].i("created_at") ?: 0) != Fmt.day(at)) Text(Fmt.dayLabel(at), Modifier.padding(horizontal = Gap.edge).padding(top = 20.dp, bottom = 4.dp), style = Type.h3)
                    val to = n.i("activity_id")?.let { "anime-activity:$it" } ?: n.obj("thread").i("id")?.let { "anime-thread:$it" } ?: m?.let { "title:${it.id}" } ?: who?.let { "user:${it.name}" }
                    Row(Modifier.fillMaxWidth().press(on = to != null) { Nav.open(to!!) }.padding(horizontal = Gap.edge, vertical = 9.dp), Arrangement.spacedBy(14.dp), Alignment.CenterVertically) {
                        Box(Modifier.width(44.dp), Alignment.Center) { if (who != null) Face(who.face, who.name, 40.dp, ring = who.tint) else if (m != null) Picture(m.cover, Modifier.width(40.dp).aspectRatio(0.7f), Sleeve) else Glyph(R.drawable.ic_bell, 18.dp, ink.ink3) }
                        Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
                            val text = n.s("text").ifEmpty { listOf(who?.name ?: "", n.s("context").trim().replace("your activity", "your post").replace("activity you're", "a post you're")).filter { it.isNotEmpty() }.joinToString(" ") }
                            Text(text, style = Type.body.copy(fontSize = 15.sp, lineHeight = 21.sp), maxLines = 3)
                            val on = n.obj("thread").s("title")
                            Text(listOf(on, Fmt.clock(at)).filter { it.isNotEmpty() }.joinToString(" · "), color = ink.ink3, style = Type.small, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        }
                        if (i < fresh && group.isEmpty()) Dot()
                    }
                }
                item(if (p.items.isEmpty()) "wait" else "end") { Foot(p, Modifier.padding(horizontal = Gap.edge), "Nothing has come in.") }
            }
        }
    }
}

/** `anime-people:<user id>/<following|followers>`. */
@Composable
fun PeoplePage(e: Entry) {
    val id = e.arg.substringBefore('/')
    var side by rememberSaveable { mutableStateOf(e.arg.substringAfter('/', "following")) }
    val p = e.keep("people $side") { paged(it, "/anime/follows/$id", "which" to side, key = Person::id, make = ::Person) }
    val state = rememberLazyListState()
    More(state) { p.more() }
    Page("People") {
        Column {
            Row(Modifier.padding(horizontal = Gap.edge, vertical = 11.dp), Arrangement.spacedBy(8.dp)) {
                Chip("Following", side == "following") { side = "following" }
                Chip("Followers", side == "followers") { side = "followers" }
                Spacer(Modifier.weight(1f))
                RoundButton(R.drawable.ic_search, "Find people", size = 36.dp) { Nav.open("anime-find:users") }
            }
            Rule()
            Flow(null, state = state, busy = p.busy, again = { AniList.scopeForget { p.again() } }) {
                items(p.items, { "u${it.id}" }) { Someone(it) }
                item(if (p.items.isEmpty()) "wait" else "end") { Foot(p, Modifier.padding(horizontal = Gap.edge), "Nobody yet.") }
            }
        }
    }
}

// ── writing ─────────────────────────────────────────────────────────────────

/** Drafts wait here while Tubcal is open and after, one for each place you write to. */
private object Drafts {
    private val c = Choices("anime")
    var all by c("drafts", JsonObject(emptyMap()))
}

/** `status`, `reply:<post>`, `comment:<thread>[:<comment>:<name>]`, `thread:<title>`. */
@Composable
fun WritePage(e: Entry) {
    val a = e.arg.split(':')
    val what = a[0]
    var title by rememberSaveable { mutableStateOf(Drafts.all.obj(e.arg).s("title")) }
    var text by rememberSaveable(stateSaver = TextFieldValue.Saver) { mutableStateOf(TextFieldValue(Drafts.all.obj(e.arg).s("text"))) }
    var seen by rememberSaveable { mutableStateOf(false) }
    var busy by remember { mutableStateOf(false) }
    LaunchedEffect(title, text.text) {
        delay(500)
        Drafts.all = if (title.isBlank() && text.text.isBlank()) JsonObject(Drafts.all.filterKeys { it != e.arg }) else Drafts.all.with(e.arg to of("title" to title, "text" to text.text))
    }
    val ready = text.text.isNotBlank() && (what != "thread" || title.trim().length in 6..120)
    fun send() {
        busy = true
        Core.scope.launch {
            try {
                val t = text.text.trim()
                when (what) {
                    "status" -> AniList.post("/anime/activity", "text" to t)
                    "reply" -> AniList.post("/anime/activity/${a[1]}/reply", "text" to t)
                    "comment" -> AniList.post("/anime/thread/${a[1]}/comment", "text" to t, "parent_id" to a.getOrNull(2)?.toLongOrNull())
                    else -> AniList.post("/anime/threads", "media_id" to a[1].toLong(), "title" to title.trim(), "text" to t)
                }
                AniList.forget()
                text = TextFieldValue("")
                Drafts.all = JsonObject(Drafts.all.filterKeys { it != e.arg })
                Sent.turn++
                Nav.back()
                Say.it(if (what == "status") "Your post is on AniList" else if (what == "thread") "Your discussion is on AniList" else "Your reply is on AniList")
            } catch (x: Exception) {
                Say.failed(x)
            } finally {
                busy = false
            }
        }
    }
    Page(when (what) { "status" -> "New post"; "thread" -> "New discussion"; else -> a.getOrNull(3)?.let { "Reply to $it" } ?: "Reply" }, actions = {
        Button("Post", Modifier.padding(end = 8.dp), on = ready, busy = busy, small = true, caps = false) { send() }
    }) {
        Column(Modifier.imePadding()) {
            Row(Modifier.padding(horizontal = Gap.edge, vertical = 11.dp), Arrangement.spacedBy(8.dp)) {
                Chip("Write", !seen) { seen = false }
                Chip("See it", seen) { seen = true }
            }
            if (seen) {
                val s by produceState<Said?>(null, text.text) { value = Lib.ask("draft", "text" to text.text, "tint" to "").let { Said(it.s("md"), it.list("pictures").texts(), false, false) } }
                Flow(null, Modifier.weight(1f)) {
                    item {
                        Column(Modifier.padding(horizontal = Gap.edge, vertical = 14.dp), Arrangement.spacedBy(12.dp)) {
                            if (title.isNotBlank()) Text(title, style = Type.h2)
                            if (text.text.isBlank()) Text("Nothing written yet.", color = ink.ink3, style = Type.small)
                            s?.let { x -> if (x.md.isNotBlank()) MarkedText(x.md, Type.body); if (x.pictures.isNotEmpty()) Shots(x.pictures, Modifier, 12) }
                        }
                    }
                }
            } else {
                Column(Modifier.weight(1f).padding(horizontal = Gap.edge), Arrangement.spacedBy(10.dp)) {
                    if (what == "thread") Field(title, { title = it.take(120) }, hint = "What it's about, in 6 to 120 letters")
                    Paper(text, { text = it }, Modifier.weight(1f), if (what == "status") "What are you watching?" else "Write here")
                }
                Marks(text) { text = it }
            }
        }
    }
}

/** A whole sheet to write on. */
@Composable
internal fun Paper(v: TextFieldValue, change: (TextFieldValue) -> Unit, modifier: Modifier, hint: String) {
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) {
        delay(160)
        runCatching { focus.requestFocus() }
    }
    androidx.compose.foundation.text.BasicTextField(v, change, modifier.fillMaxWidth().focusRequester(focus), textStyle = Type.body.copy(color = ink.ink, fontSize = 16.5.sp, lineHeight = 25.sp), cursorBrush = androidx.compose.ui.graphics.SolidColor(ink.shu), keyboardOptions = androidx.compose.foundation.text.KeyboardOptions(capitalization = androidx.compose.ui.text.input.KeyboardCapitalization.Sentences)) { inner ->
        Box(Modifier.fillMaxSize().padding(vertical = 8.dp)) {
            if (v.text.isEmpty()) Text(hint, color = ink.ink3, style = Type.body.copy(fontSize = 16.5.sp))
            inner()
        }
    }
}

/** AniList's own marks, over the keyboard: what's selected goes between them. */
@Composable
internal fun Marks(v: TextFieldValue, change: (TextFieldValue) -> Unit) {
    fun around(a: String, b: String = a, hint: String = "") {
        val (from, to) = v.selection.min to v.selection.max
        val mid = v.text.substring(from, to).ifEmpty { hint }
        change(TextFieldValue(v.text.take(from) + a + mid + b + v.text.drop(to), TextRange(from + a.length, from + a.length + mid.length)))
    }
    Column(Modifier.background(ink.bg)) {
        Rule()
        Row(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = 10.dp, vertical = 5.dp)) {
            RoundButton(R.drawable.ic_bold, "Bold") { around("__") }
            RoundButton(R.drawable.ic_italic, "Italic") { around("_") }
            RoundButton(R.drawable.ic_strikethrough, "Crossed out") { around("~~") }
            RoundButton(R.drawable.ic_eye_off, "Spoiler") { around("~!", "!~") }
            RoundButton(R.drawable.ic_link, "Link") { around("[", "](https://)", "words") }
            RoundButton(R.drawable.ic_image, "Picture by its address") { around("img100%(", ")", "https://") }
            RoundButton(R.drawable.ic_quote, "Quote") { around("\n>", "\n") }
            RoundButton(R.drawable.ic_list, "List") { around("\n- ", "") }
        }
    }
}

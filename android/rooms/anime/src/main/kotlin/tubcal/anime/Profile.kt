package tubcal.anime

import androidx.activity.compose.BackHandler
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
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonObject
import tubcal.R
import tubcal.anilist.AniList
import tubcal.core.*
import tubcal.ui.*
import tubcal.ui.Trouble

/** Somebody's page: who they are, what they love, what they watch, and how alike you are. */
@Composable
fun UserPage(e: Entry) {
    val name = e.arg
    val l = e.load { again -> if (again) AniList.forget(); AniList.get("/anime/user/${android.net.Uri.encode(name)}").asObj.also { v -> main { v.list("favourites").objs().forEach(Desk::meet) } } }
    val state = rememberLazyListState()
    val v = l.value ?: return Column {
        TopBar(name)
        Await(l)
    }
    val p = remember(v) { Person(v) }
    val tabs = listOfNotNull("About", "Loves", "List", "Posts", "Numbers", if (p.me || !AniList.connected) null else "You two")
    var tab by rememberSaveable { mutableStateOf("About") }
    val high = 150.dp
    // what a part of the page needs is asked for when it's opened
    // (the list below runs again as soon as `tab` changes, before what the new one needs is there)
    val now = tab
    val bio = if (now == "About") bioOf(v.s("about"), v.s("color")) else null
    val list = if (now == "List") e.load("list") { shelvesOf(AniList.get("/anime/user/${android.net.Uri.encode(name)}/list")) } else null
    val posts = if (now == "Posts") e.keep("posts") { userPosts(it, p.id) } else null
    val stats = if (now == "Numbers") e.load("stats") { AniList.get("/anime/user/${android.net.Uri.encode(name)}/stats").asObj } else null
    val both = if (now == "You two") e.load("both") { AniList.get("/anime/compare/${android.net.Uri.encode(name)}").asObj } else null
    var shelf by rememberSaveable { mutableStateOf("CURRENT") }
    if (posts != null) More(state) { posts.more() }
    val st = v.obj("stats")
    Box(Modifier.fillMaxSize()) {
        Flow(null, state = state, busy = l.busy, again = l::again) {
            item("top") {
                Box {
                    val tint = p.tint ?: ink.sunken
                    val banner = v.s("banner")
                    Box(Modifier.fillMaxWidth().height(high + statusHeight()).graphicsLayer { translationY = if (state.firstVisibleItemIndex == 0) state.firstVisibleItemScrollOffset * 0.35f else 0f }.melt(0.55f)) {
                        if (banner.isNotEmpty()) Picture(banner, Modifier.fillMaxSize(), RoundedCornerShape(0.dp), ground = tint) else Box(Modifier.fillMaxSize().background(tint.copy(alpha = 0.5f)))
                        Box(Modifier.fillMaxSize().background(Brush.verticalGradient(0f to Color(0x55000000), 0.45f to Color.Transparent)))
                    }
                    Row(Modifier.fillMaxWidth().padding(start = Gap.edge, end = Gap.edge, top = high + statusHeight() - 48.dp), Arrangement.spacedBy(16.dp), Alignment.Bottom) {
                        Picture(p.face, Modifier.size(96.dp).border(3.dp, ink.bg, RoundedCornerShape(Round.l)).press(RoundedCornerShape(Round.l), label = "See the picture") { Viewer.show(p.face, p.name) }, RoundedCornerShape(Round.l), align = Alignment.TopCenter)
                        Column(Modifier.weight(1f).padding(bottom = 4.dp)) {
                            Text(p.name, style = Type.h2, maxLines = 2)
                            Text("Here since ${java.time.Instant.ofEpochSecond(v.i("created_at") ?: 0).atZone(java.time.ZoneId.systemDefault()).year}" + if (v.b("is_follower")) ", follows you" else "", color = ink.ink3, style = Type.small)
                        }
                    }
                }
            }
            item("figures") {
                Row(Modifier.fillMaxWidth().padding(horizontal = Gap.edge).padding(top = 18.dp), Arrangement.spacedBy(14.dp)) {
                    Figure(Fmt.grouped(st.i("count") ?: 0), "titles", Modifier.weight(1f)) { tab = "List" }
                    Figure("${((st.i("minutes") ?: 0) / 1440)}", "days watched", Modifier.weight(1f)) { tab = "Numbers" }
                    Figure(Fmt.count(v.i("followers_count") ?: 0), "followers", Modifier.weight(1f)) { Nav.open("anime-people:${p.id}/followers") }
                    Figure(Fmt.count(v.i("following_count") ?: 0), "following", Modifier.weight(1f)) { Nav.open("anime-people:${p.id}/following") }
                }
                Row(Modifier.padding(horizontal = Gap.edge).padding(top = 14.dp), Arrangement.spacedBy(10.dp)) {
                    if (p.me) Button("Edit your profile", icon = R.drawable.ic_pencil, kind = Kind.Line, small = true) { Nav.open("anime-me") }
                    else if (AniList.connected) Follow(p)
                }
            }
            item("tabs") { Tabs(tabs.map { Tab(it) }, tabs.indexOf(tab).coerceAtLeast(0), modifier = Modifier.padding(top = 8.dp)) { tab = tabs[it] } }
            when (now) {
                "About" -> {
                    if (v.s("about").isBlank()) item("nobio") { Text("${p.name} hasn't written anything here.", Modifier.padding(Gap.edge), ink.ink3, style = Type.small) }
                    else if (bio != null) bio(this, v)
                    val was = v.list("previous_names").texts()
                    if (was.isNotEmpty()) item("was") { Text("Used to be ${was.joinToString(", ")}", Modifier.padding(horizontal = Gap.edge, vertical = 16.dp), ink.ink3, style = Type.small) }
                }
                "Loves" -> {
                    val titles = v.list("favourites").objs().map(::Media)
                    if (titles.isNotEmpty()) item("f1") { Column { Heading("Anime", note = "${titles.size}"); Covers(titles) } }
                    val c = v.list("favourite_characters").objs()
                    if (c.isNotEmpty()) item("f2") { Column { Heading("Characters", note = "${c.size}"); People(c.map { Triple(it, "", "character:${it.s("id")}") }) } }
                    val s = v.list("favourite_staff").objs()
                    if (s.isNotEmpty()) item("f3") { Column { Heading("People", note = "${s.size}"); People(s.map { Triple(it, "", "person:${it.s("id")}") }) } }
                    val studios = v.list("favourite_studios").objs()
                    if (studios.isNotEmpty()) item("f4") { Column { Heading("Studios"); FlowRow(Modifier.padding(horizontal = Gap.edge), Arrangement.spacedBy(8.dp), Arrangement.spacedBy(8.dp)) { studios.forEach { x -> Tag(x.s("name")) { Nav.open("studio:${x.s("id")}") } } } } }
                    if (titles.isEmpty() && c.isEmpty() && s.isEmpty() && studios.isEmpty()) item("f0") { Text("No favourites yet.", Modifier.padding(Gap.edge), ink.ink3, style = Type.small) }
                }
                "List" -> {
                    val all = list!!.value
                    if (all == null) item("lw") { Await(list, "Reading the list") }
                    else if (all.isEmpty()) item("l0") { Text("Nothing on the list, or it's private.", Modifier.padding(Gap.edge), ink.ink3, style = Type.small) }
                    else {
                        // the shelf you chose, else the first with something on it
                        val on = shelf.takeIf { x -> all.any { it.status == x } } ?: Terms.shelves.firstOrNull { (k, _) -> all.any { it.status == k } }?.first
                        item("shelves") {
                            Row(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = Gap.edge, vertical = 14.dp), Arrangement.spacedBy(8.dp)) {
                                Terms.shelves.forEach { (k, n) -> val c = all.count { it.status == k }; if (c > 0) Chip(n, k == on, note = "$c") { shelf = k } }
                            }
                        }
                        items(all.filter { it.status == on }, { "l${it.media.id}" }) { k -> TitleLine(k.media, listOf(k.media.whenOut, if (k.status == "COMPLETED") "" else if (k.progress > 0) "episode ${k.progress}" else "").filter { it.isNotEmpty() }.joinToString(" · ")) {
                            val s = Terms.score(v.s("score_format"), k.score)
                            if (s.isNotEmpty()) Text(s, color = ink.ink2, style = Type.h3) else Mine(k.media)
                        } }
                    }
                }
                "Posts" -> {
                    items(posts!!.items, { "p${it.id}" }) { PostRow(it) }
                    item("pe") { Foot(posts, Modifier.padding(horizontal = Gap.edge), "No posts yet.") }
                }
                "Numbers" -> stats!!.value?.let { numbers(it, st) } ?: item("sw") { Await(stats, "Counting") }
                else -> both!!.value?.let { two(it, p.name) } ?: item("bw") { Await(both, "Laying your lists side by side") }
            }
        }
        Held(state, 2, tabs.map { Tab(it) }, tabs.indexOf(tab).coerceAtLeast(0)) { tab = tabs[it] }
        TopBar(p.name, scrolled(state, 60.dp, high - 80.dp), over = true) {
            val on = scrolled(state, 60.dp, high - 80.dp) > 0.6f
            val url = v.s("site_url").ifEmpty { "https://anilist.co/user/${p.name}" }
            Clear(!on) { RoundButton(R.drawable.ic_share, "Share", tint = if (on) null else Color.White) { Window.share(url, p.name) } }
        }
    }
}

private suspend fun shelvesOf(v: kotlinx.serialization.json.JsonElement): List<Kept> {
    val seen = HashSet<Long>()
    val rows = if (v.list("lists").isNotEmpty()) v.list("lists").objs().filter { !it.b("custom") }.flatMap { l -> l.list("entries").objs() } else v.list("items").objs()
    return rows.map { Kept(it, Media(it.obj("media"))) }.filter { it.media.id > 0 && seen.add(it.media.id) }.sortedByDescending { it.updated }
}

private fun userPosts(scope: kotlinx.coroutines.CoroutineScope, id: Long) = postsOf(scope, "user_id" to id)

// ── what they wrote ─────────────────────────────────────────────────────────

private class Bio(val parts: List<JsonObject>, val ask: (Int) -> Unit)

/** A bio, block by block, as anilist.co draws it; and what's kept back, opened one by one. */
@Composable
private fun bioOf(text: String, colour: String): Bio? {
    var open by rememberSaveable(text) { mutableStateOf(listOf<Int>()) }
    val v by produceState<List<JsonObject>?>(null, text, open) {
        if (text.isBlank()) return@produceState
        val b = Lib.ask("bio", "text" to text, "some" to open, "tint" to "")
        val ids = b.list("cards").mapNotNull { it.text().toLongOrNull() }.filter { Desk.media(it) == null }
        value = b.list("parts").objs()
        // the titles it links are shown as cards
        ids.chunked(25).forEach { c -> runCatching { AniList.get("/anime/media_cards", "ids" to c.joinToString(",")).let { r -> main { Desk.meetAll(r.list("items").ifEmpty { r.asList }) } } } }
    }
    return v?.let { l -> Bio(l) { n -> open = open + n } }
}

private operator fun Bio.invoke(scope: LazyListScope, @Suppress("UNUSED_PARAMETER") v: JsonObject) = scope.items(parts) { p -> BioPart(p, ask) }

@Composable
private fun BioPart(p: JsonObject, ask: (Int) -> Unit) {
    val f = p.obj("float")
    Column(Modifier.fillMaxWidth().padding(top = 8.dp).then(if (p.b("quote")) Modifier.padding(horizontal = Gap.edge).background(ink.sunken, RoundedCornerShape(Round.m)).padding(vertical = 10.dp) else Modifier)) {
        // a picture that stands to one side on a wide page goes over the words on a phone
        if (f.s("url").isNotEmpty()) BioPicture(f.s("url"), f.int("width").coerceAtMost(220), 0f, false)
        p.list("blocks").objs().forEach { BioBlock(it, ask) }
    }
}

@Composable
private fun BioPicture(url: String, width: Int, share: Float, center: Boolean) {
    var there by remember(url) { mutableStateOf(true) }
    if (!there) return
    BoxWithConstraints(Modifier.fillMaxWidth().padding(horizontal = Gap.edge, vertical = 6.dp), if (center) Alignment.TopCenter else Alignment.TopStart) {
        val w = if (share > 0) maxWidth * share.coerceAtMost(1f) else if (width > 0) width.dp.coerceAtMost(maxWidth) else maxWidth
        coil3.compose.AsyncImage(url, "Picture", Modifier.width(w).heightIn(max = 560.dp).press(Sleeve) { Viewer.show(url) }, contentScale = ContentScale.FillWidth, onError = { there = false })
    }
}

@Composable
private fun BioBlock(b: JsonObject, ask: (Int) -> Unit) {
    val gap = Modifier.padding(horizontal = Gap.edge, vertical = 5.dp)
    val align = if (b.b("center")) TextAlign.Center else TextAlign.Start
    when (b.s("k")) {
        "Text" -> Row(gap.fillMaxWidth(), Arrangement.spacedBy(8.dp)) {
            if (b.s("marker").isNotEmpty()) Text(b.s("marker"), color = ink.ink3, style = Type.body)
            MarkedText(b.s("md"), Type.body.copy(textAlign = align), Modifier.weight(1f))
        }
        "Head" -> MarkedText(b.s("md"), (if (b.int("level") <= 2) Type.h2 else Type.h3).copy(textAlign = align), gap.fillMaxWidth().padding(top = 8.dp))
        "Code" -> Text(b.s("text"), gap.fillMaxWidth(), ink.ink2, style = Type.small.copy(fontFamily = Face.mono, textAlign = align))
        "Picture" -> BioPicture(b.s("url"), b.int("width"), (b.f("share") ?: 0.0).toFloat(), b.b("center"))
        "Card" -> Desk.media(b.i("id") ?: 0)?.let { m ->
            Row(gap.fillMaxWidth().border(1.dp, ink.rule, RoundedCornerShape(Round.m)).press(RoundedCornerShape(Round.m)) { Nav.open("title:${m.id}") }.padding(10.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
                Cover(m, Modifier.width(40.dp))
                Column(Modifier.weight(1f)) {
                    Title(m.title)
                    Facts(Terms.format(m.format), m.whenOut)
                }
            }
        }
        "Video" -> BlockView(b)
        "Rule" -> Rule(gap.padding(vertical = 10.dp))
        "Secret" -> Row(gap.fillMaxWidth(), if (b.b("center")) Arrangement.Center else Arrangement.Start) { Button(if (b.b("fold")) "Open" else "Show spoiler", kind = Kind.Line, small = true, caps = false, icon = if (b.b("fold")) R.drawable.ic_chevron_down else R.drawable.ic_eye) { ask(b.int("n")) } }
    }
}

// ── the numbers ─────────────────────────────────────────────────────────────

/** Columns standing on a line, the tallest in ink. */
@Composable
private fun Columns(l: List<Pair<String, Long>>) {
    val most = l.maxOfOrNull { it.second }?.coerceAtLeast(1) ?: return
    Row(Modifier.fillMaxWidth().padding(horizontal = Gap.edge).height(150.dp), Arrangement.spacedBy(if (l.size > 16) 2.dp else 5.dp), Alignment.Bottom) {
        l.forEach { (name, n) ->
            Column(Modifier.weight(1f), Arrangement.spacedBy(5.dp), Alignment.CenterHorizontally) {
                if (l.size <= 12) Text(if (n > 0) "$n" else "", color = ink.ink3, style = Type.tiny, maxLines = 1)
                Box(Modifier.fillMaxWidth().height((100f * n / most).coerceAtLeast(1f).dp).background(if (n == most) ink.ink else ink.ink4, RoundedCornerShape(topStart = 3.dp, topEnd = 3.dp)))
                if (l.size <= 12) Text(name, color = ink.ink2, style = Type.tiny, maxLines = 1)
            }
        }
    }
    if (l.size > 12) Row(Modifier.fillMaxWidth().padding(horizontal = Gap.edge).padding(top = 5.dp), Arrangement.SpaceBetween) { listOf(l.first(), l[l.size / 2], l.last()).forEach { Text(it.first, color = ink.ink3, style = Type.tiny) } }
}

private fun mean(x: JsonObject) = (x.f("mean") ?: 0.0).let { if (it > 0) "${Math.round(it)}" else "" }

private fun LazyListScope.numbers(s: JsonObject, st: JsonObject) {
    val format = s.s("score_format")
    item("n1") {
        Row(Modifier.fillMaxWidth().padding(horizontal = Gap.edge).padding(top = 20.dp), Arrangement.spacedBy(14.dp)) {
            Figure(Fmt.grouped(st.i("episodes") ?: 0), "episodes", Modifier.weight(1f))
            Figure(Fmt.grouped((st.i("minutes") ?: 0) / 60), "hours", Modifier.weight(1f))
            Figure(st.f("mean")?.takeIf { it > 0 }?.let { "%.1f".format(java.util.Locale.UK, it) } ?: "–", "mean score", Modifier.weight(1f))
        }
    }
    val scores = s.list("scores").objs()
    val steps = when (format) { "POINT_3" -> 3; "POINT_5" -> 5; else -> 10 }
    val by = LongArray(steps)
    scores.forEach { r -> val k = r.f("key") ?: 0.0; if (k > 0) by[(Math.round(if (format == "POINT_100" || format == "POINT_10_DECIMAL") k / 10 else k).toInt().coerceIn(1, steps)) - 1] += r.i("count") ?: 0 }
    if (by.any { it > 0 }) item("n2") { Column { Heading("Scores given", note = if (format == "POINT_100") "in tens" else ""); Columns(by.mapIndexed { i, n -> (if (format == "POINT_3") listOf("Not for me", "Fine", "Loved it")[i] else "${i + 1}") to n }) } }
    val years = s.list("release_years").objs().mapNotNull { r -> r.i("key")?.let { it to (r.i("count") ?: 0) } }.toMap()
    if (years.size > 1) item("n3") { Column { Heading("From which years", note = "most from ${years.maxBy { it.value }.key}"); Columns((years.keys.min()..years.keys.max()).map { "$it" to (years[it] ?: 0) }) } }
    fun bars(title: String, rows: List<JsonObject>, to: (JsonObject) -> (() -> Unit)?, name: (JsonObject) -> String = { it.s("name") }) {
        if (rows.isEmpty()) return
        val most = rows.maxOf { it.i("count") ?: 0 }.coerceAtLeast(1)
        item("b$title") {
            Column {
                Heading(title, note = "how many, and the mean score")
                rows.forEach { r -> Bar(name(r), (r.i("count") ?: 0).toFloat() / most, listOf(Fmt.grouped(r.i("count") ?: 0), mean(r)).filter { it.isNotEmpty() }.joinToString(" · "), does = to(r)) }
            }
        }
    }
    bars("Genres", st.list("genres").objs().take(10), { r -> { Nav.open("anime-browse:genres=${r.s("genre")}") } }) { it.s("genre") }
    bars("Tags", s.list("tags").objs().take(10), { r -> { Nav.open("anime-browse:tags=${r.s("key")}") } }) { it.s("key") }
    bars("Studios", s.list("studios").objs().take(8), { r -> { Nav.open("studio:${r.s("id")}") } })
    bars("How long", s.list("lengths").objs().filter { it.s("key").isNotEmpty() }.sortedBy { it.s("key").split('-', '+').first().toIntOrNull() ?: 999 }, { null }) { r -> when (val k = r.s("key")) { "1" -> "One episode"; else -> if (k.endsWith("+")) "${k.dropLast(1)} or more" else "${k.replace('-', '–')} episodes" } }
    for ((key, title) in listOf("voice_actors" to "Voices heard most", "staff" to "People behind them")) {
        val l = s.list(key).objs()
        if (l.isNotEmpty()) item(key) { Column { Heading(title); People(l.map { Triple(it, listOf(Fmt.many(it.i("count") ?: 0, "title"), mean(it)).filter { x -> x.isNotEmpty() }.joinToString(" · "), "person:${it.s("id")}") }) } }
    }
}

// ── you and them ────────────────────────────────────────────────────────────

private fun LazyListScope.two(v: JsonObject, name: String) {
    val a = v.i("affinity")
    item("t1") {
        Column(Modifier.padding(horizontal = Gap.edge).padding(top = 24.dp), Arrangement.spacedBy(8.dp)) {
            Text(if (a == null) "–" else "$a%", style = Type.figure.copy(fontSize = 58.sp, lineHeight = 62.sp))
            Text(
                when {
                    a == null -> "Too few titles that both of you scored to say."
                    a >= 60 -> "Very alike"
                    a >= 30 -> "Alike"
                    a >= 10 -> "A little alike"
                    a >= -10 -> "Neither alike nor apart"
                    a >= -40 -> "Different tastes"
                    else -> "Opposite tastes"
                }, color = ink.ink2, style = Type.h3,
            )
            Text(listOfNotNull("${Fmt.many(v.i("shared") ?: 0, "title")} you've both seen", v.i("pairs")?.let { "$it scored by both" }, v.f("mean_diff")?.let { "${Math.round(it)} points apart on average" }).joinToString(", "), color = ink.ink3, style = Type.small)
        }
    }
    fun shows(title: String, rows: List<JsonObject>, note: (JsonObject) -> String) {
        if (rows.isEmpty()) return
        val by = rows.associate { it.obj("media").i("id") to note(it) }
        item("t$title") { Column { Heading(title); Covers(rows.map { Media(it.obj("media")) }, note = { by[it.id] ?: "" }) } }
    }
    shows("You both loved", v.list("shared_loves").objs()) { "You ${it.int("mine")}, them ${it.int("theirs")}" }
    shows("Where you part ways", v.list("disagreements").objs()) { "You ${it.int("mine")}, them ${it.int("theirs")}" }
    shows("$name's best that you haven't seen", v.list("their_picks").objs()) { "They gave it ${it.int("score")}" }
    shows("Yours that they haven't", v.list("my_picks").objs()) { "You gave it ${it.int("score")}" }
}

// ── your own profile ────────────────────────────────────────────────────────

private val colours = listOf("blue", "purple", "pink", "orange", "red", "green", "gray")
private val titles = listOf("ROMAJI" to "Romaji", "ENGLISH" to "English", "NATIVE" to "In their own script")
private val names = listOf("ROMAJI_WESTERN" to "Given name first", "ROMAJI" to "Family name first", "NATIVE" to "In their own script")
private val formats = listOf("POINT_100" to "100 points", "POINT_10_DECIMAL" to "10 points, with tenths", "POINT_10" to "10 points", "POINT_5" to "5 stars", "POINT_3" to "3 faces")
private val merges = listOf(0 to "Never", 30 to "30 minutes", 60 to "1 hour", 180 to "3 hours", 360 to "6 hours", 720 to "12 hours", 1440 to "1 day", 4320 to "3 days", 10080 to "1 week", 29160 to "Always")
private val tells = listOf(
    "ACTIVITY_MESSAGE" to "Someone sends you a message", "ACTIVITY_REPLY" to "A reply to one of your posts", "ACTIVITY_MENTION" to "You're mentioned in a post", "ACTIVITY_LIKE" to "A like on one of your posts",
    "ACTIVITY_REPLY_LIKE" to "A like on one of your replies", "ACTIVITY_REPLY_SUBSCRIBED" to "A reply under a post you follow", "THREAD_COMMENT_REPLY" to "A reply to your comment", "THREAD_COMMENT_MENTION" to "You're mentioned in a comment",
    "THREAD_SUBSCRIBED" to "A comment in a thread you follow", "THREAD_LIKE" to "A like on your thread", "THREAD_COMMENT_LIKE" to "A like on your comment", "FOLLOWING" to "Someone follows you", "RELATED_MEDIA_ADDITION" to "A title related to one of yours is added",
    "MEDIA_DATA_CHANGE" to "A title on your list changes", "MEDIA_MERGE" to "Titles on your list become one", "MEDIA_DELETION" to "A title on your list is removed",
)
private val posted = listOf("CURRENT" to "Start watching something", "REPEATING" to "Watch something again", "COMPLETED" to "Finish something", "PAUSED" to "Pause something", "DROPPED" to "Drop something", "PLANNING" to "Plan to watch something")

/** Your profile at AniList: its words, its colour, and how the account behaves. */
@Composable
fun MePage(e: Entry) {
    val l = e.load { AniList.get("/anime/settings").asObj }
    var v by remember { mutableStateOf<JsonObject?>(null) }
    LaunchedEffect(l.value) { if (v == null) v = l.value }
    var side by rememberSaveable { mutableStateOf("Words") }
    var telling by remember { mutableStateOf(false) }
    var posting by remember { mutableStateOf(false) }
    var naming by remember { mutableStateOf(false) }
    var losing by remember { mutableStateOf("") }

    /** Shown at once, then sent; put back if AniList won't have it. */
    fun set(field: String, to: Any?) {
        val was = v ?: return
        v = was.with(field to to)
        Core.scope.launch {
            try {
                val now = AniList.post("/anime/settings", field to to)
                if (now is JsonObject && now.isNotEmpty()) v = now
                if (field in setOf("score_format", "title_language", "staff_name_language", "advanced_scoring_enabled", "profile_color")) {
                    AniList.forget()
                    AniList.again()
                    if (field != "profile_color") Desk.lists(true)
                }
            } catch (x: Exception) {
                v = was
                Say.failed(x)
            }
        }
    }
    val s = v
    if (s == null) return Page("Your profile") { Await(l) }
    if (side == "Words") return BioDesk(s, { side = it }) { text, done ->
        Core.scope.launch {
            try {
                val now = AniList.post("/anime/settings", "about" to text)
                AniList.forget()
                v = if (now is JsonObject && now.isNotEmpty()) now else s.with("about" to text)
                Say.it("Your profile's words are on AniList")
                done(true)
            } catch (x: Exception) {
                Say.failed(x)
                done(false)
            }
        }
    }
    Page("Your profile") {
        Column {
            Sides(side) { side = it }
            Flow(null) {
                item {
                    Group("Your colour") {
                        FlowRow(Modifier.padding(16.dp), Arrangement.spacedBy(12.dp), Arrangement.spacedBy(12.dp)) {
                            colours.forEach { c ->
                                val on = s.s("profile_color") == c
                                Box(Modifier.size(44.dp).border(if (on) 2.dp else 0.dp, if (on) ink.ink else Color.Transparent, CircleShape).padding(5.dp).background(shade(c)!!, CircleShape).press(CircleShape, label = c) { set("profile_color", c) }, Alignment.Center) { if (on) Glyph(R.drawable.ic_check, 16.dp, Color.White) }
                            }
                        }
                    }
                }
                item {
                    Group("How things are written") {
                        Choose("Titles", "", titles, s.s("title_language").removeSuffix("_STYLISED")) { set("title_language", it) }
                        Choose("People's names", "", names, s.s("staff_name_language")) { set("staff_name_language", it) }
                        Choose("Scores", "Those you gave are turned into the new scale.", formats, s.s("score_format")) { set("score_format", it) }
                        Switch("Score part by part", "Story, characters, pictures and so on, for the 10 and 100 point scales.", s.b("advanced_scoring_enabled")) { set("advanced_scoring_enabled", it) }
                    }
                }
                item {
                    Group("Your own lists") {
                        s.list("custom_lists").texts().forEach { n -> Setting(n) { RoundButton(R.drawable.ic_trash_2, "Take away $n", glyph = 17.dp) { losing = n } } }
                        Setting("Add a list", icon = R.drawable.ic_plus, does = { naming = true })
                    }
                }
                item {
                    Group("What others see") {
                        Setting("What your list posts", "On your profile, as you watch.", does = { posting = true }) { Glyph(R.drawable.ic_chevron_right, 16.dp, ink.ink3) }
                        Choose("Put list posts together", "Several episodes in a row become one post.", merges, s.int("activity_merge_time")) { set("activity_merge_time", it) }
                        Switch("Messages only from people you follow", "", s.b("restrict_messages")) { set("restrict_messages", it) }
                    }
                }
                item {
                    Group("Your inbox") {
                        Switch("New episodes", "A line in your inbox when one of yours airs.", s.b("airing_notifications")) { set("airing_notifications", it) }
                        Setting("What else goes there", does = { telling = true }) { Glyph(R.drawable.ic_chevron_right, 16.dp, ink.ink3) }
                    }
                }
                item { Text("All of this is kept by AniList and is the same everywhere you use it.", Modifier.padding(horizontal = Gap.edge, vertical = 20.dp), ink.ink3, style = Type.small) }
            }
        }
    }
    if (telling) Sheet({ telling = false }, tall = true) { _ ->
        SheetTitle("What goes to your inbox")
        val on = s.list("notification_options").objs().associate { it.s("type") to it.b("enabled") }
        tells.forEach { (k, name) -> Switch(name, "", on[k] ?: true) { x -> set("notification_options", tells.map { (t, _) -> of("type" to t, "enabled" to if (t == k) x else on[t] ?: true) }) } }
    }
    if (posting) Sheet({ posting = false }) { _ ->
        SheetTitle("What your list posts", note = "A post for the people who follow you, each time you do one of these.")
        val off = s.list("disabled_list_activity").objs().associate { it.s("type") to it.b("disabled") }
        posted.forEach { (k, name) -> Switch(name, "", off[k] != true) { x -> set("disabled_list_activity", posted.map { (t, _) -> of("type" to t, "disabled" to if (t == k) !x else off[t] ?: false) }) } }
    }
    fun lists(does: suspend () -> kotlinx.serialization.json.JsonElement) = Core.scope.launch {
        try {
            val now = does()
            if (now is JsonObject && now.has("custom_lists")) v = now else l.again()
            AniList.again()
        } catch (x: Exception) {
            Say.failed(x)
        }
    }
    if (naming) Sheet({ naming = false }) { close ->
        var name by remember { mutableStateOf("") }
        SheetTitle("A list of your own")
        Field(name, { name = it.take(60) }, Modifier.padding(horizontal = Gap.edge), hint = "Its name", open = true)
        Button("Add it", Modifier.padding(Gap.edge).fillMaxWidth(), on = name.isNotBlank(), caps = false) { close { lists { AniList.post("/anime/customlists", "name" to name.trim()) } } }
    }
    if (losing.isNotEmpty()) Sure("Take away $losing?", "The titles on it stay on your list.", "Take it away", { losing = "" }) { val n = losing; lists { AniList.delete("/anime/customlists/${android.net.Uri.encode(n)}") } }
}

@Composable
private fun Sides(on: String, does: (String) -> Unit) = Row(Modifier.padding(horizontal = Gap.edge, vertical = 11.dp), Arrangement.spacedBy(8.dp)) {
    Chip("Its words", on == "Words") { does("Words") }
    Chip("The account", on != "Words") { does("Account") }
}

/** Where your profile's words are written, and seen as others will. */
@Composable
private fun BioDesk(s: JsonObject, side: (String) -> Unit, save: (String, (Boolean) -> Unit) -> Unit) {
    val there = s.s("about")
    var text by rememberSaveable(stateSaver = TextFieldValue.Saver) { mutableStateOf(TextFieldValue(there)) }
    var seen by rememberSaveable { mutableStateOf(false) }
    var busy by remember { mutableStateOf(false) }
    var leaving by remember { mutableStateOf(false) }
    BackHandler(text.text != there) { leaving = true }
    Page("Your profile", actions = {
        RoundButton(if (seen) R.drawable.ic_pencil else R.drawable.ic_eye, if (seen) "Write" else "See it") { seen = !seen }
        Button("Save", Modifier.padding(end = 8.dp), on = text.text != there, busy = busy, small = true, caps = false) {
            busy = true
            save(text.text) { busy = false }
        }
    }) {
        Column(Modifier.imePadding()) {
            Sides("Words") { if (text.text != there) leaving = true else side(it) }
            Rule()
            if (seen) {
                val bio = bioOf(text.text, s.s("profile_color"))
                Flow(null, Modifier.weight(1f)) { if (bio != null) bio(this, s) }
            } else {
                Paper(text, { text = it }, Modifier.weight(1f).padding(horizontal = Gap.edge), "Anything you'd like people to know. Pictures, links and headings work.")
                Marks(text) { text = it }
            }
        }
    }
    if (leaving) Sure("Leave without saving?", "What you changed here goes back to how it was.", "Leave", { leaving = false }, danger = false) { Nav.back() }
}

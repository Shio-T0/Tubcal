package tubcal.anime

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import java.time.LocalDate
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonObject
import tubcal.R
import tubcal.anilist.AniList
import tubcal.core.*
import tubcal.ui.*

/** {year, month, day}, any of them missing: "7 July 1996". */
internal fun dated(b: JsonObject): String {
    val (y, m, d) = Triple(b.i("year"), b.int("month"), b.int("day"))
    val day = if (m in 1..12 && d in 1..31) runCatching { Fmt.dayMonth(LocalDate.of(2000, m, d)) }.getOrDefault("") else if (m in 1..12) java.time.Month.of(m).getDisplayName(java.time.format.TextStyle.FULL, java.util.Locale.UK) else ""
    return listOf(day, y?.takeIf { it > 0 }?.toString() ?: "").filter { it.isNotEmpty() }.joinToString(" ")
}

/** How a character, a person or a studio is kept in Saved, as the desktop writes it. */
private fun entity(kind: String, v: JsonObject) = of(
    "id" to "anilist-$kind:${v.s("id")}", "platform" to "anime", "title" to v.s("name"), "thumbnail" to v.s("image").ifEmpty { null },
    "url" to "/anime/${if (kind == "staff") "voice" else kind}/${v.s("id")}",
    "source" to when (kind) {
        "character" -> v.list("appearances").objs().firstOrNull()?.obj("media")?.s("title")
        "staff" -> v.list("occupations").texts().firstOrNull()
        else -> "Studio"
    },
    "extra" to of("kind" to kind, "anilist_id" to v.i("id"), "native" to v.s("native").ifEmpty { null }),
)

@Composable
private fun Doing(v: JsonObject, kind: String) = Row {
    tubcal.pages.SaveButton(entity(kind, v))
    RoundButton(R.drawable.ic_share, "Share") { Window.share(v.s("site_url"), v.s("name")) }
}

/** The top of a page about somebody: their portrait, their name, and what's known of them in a few lines. */
@Composable
private fun Somebody(v: JsonObject, kind: String, facts: List<Pair<String, String>>) {
    Row(Modifier.padding(horizontal = Gap.edge).padding(top = 18.dp), Arrangement.spacedBy(20.dp)) {
        Picture(v.s("image"), Modifier.width(132.dp).aspectRatio(0.72f).press(Sleeve, label = "See the picture") { Viewer.show(v.s("image"), v.s("name")) }, Sleeve, align = Alignment.TopCenter)
        Column(Modifier.weight(1f), Arrangement.spacedBy(8.dp)) {
            Title(v.s("name"), Type.h2.copy(fontSize = 27.sp, lineHeight = 32.sp), lines = 4)
            if (v.s("native").isNotEmpty() && v.s("native") != v.s("name")) Text(v.s("native"), color = ink.ink2, style = Type.body)
            facts.filter { it.second.isNotBlank() }.forEach { (k, x) ->
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    if (k.isNotEmpty()) Text(k, color = ink.ink3, style = Type.small)
                    Text(x, Modifier.weight(1f), ink.ink, style = Type.small)
                }
            }
        }
    }
    val n = v.i("favourites") ?: 0
    var liked by remember(v) { mutableStateOf(v.b("is_favourite")) }
    Row(Modifier.padding(horizontal = Gap.edge).padding(top = 16.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
        if (AniList.connected) Button(if (liked) "A favourite" else "Favourite", icon = if (liked) R.drawable.ic_heart_fill else R.drawable.ic_heart, kind = Kind.Line, small = true) {
            liked = !liked
            favourite(kind, v.i("id") ?: 0, v.s("name"), liked) { ok -> if (!ok) liked = !liked }
        }
        if (n > 0) Text("A favourite of ${Fmt.many(n, "person", "people")}", color = ink.ink3, style = Type.small)
    }
}

/** What AniList's people have written on them; anything that gives a story away is kept back until asked for. */
@Composable
private fun Life(v: JsonObject) {
    var shown by rememberSaveable { mutableStateOf(false) }
    var whole by rememberSaveable { mutableStateOf(false) }
    val b by produceState<JsonObject?>(null, v, shown) { value = Lib.ask("words", "text" to v.s("description"), "shown" to shown).asObj }
    val hidden = v.list("spoiler_aliases").texts()
    val said = b ?: return
    if (!said.b("empty")) MarkedText(said.s("md"), Type.reading.copy(fontSize = 16.sp, lineHeight = 25.sp), Modifier.padding(horizontal = Gap.edge).padding(top = 20.dp), lines = if (whole) Int.MAX_VALUE else 10)
    Row(Modifier.padding(horizontal = 8.dp).padding(top = 6.dp)) {
        if (said.s("md").length > 420) Button(if (whole) "Less" else "More", kind = Kind.Quiet, small = true) { whole = !whole }
        if (said.b("spoilers") || hidden.isNotEmpty()) Button(if (shown) "Hide what gives it away" else "Show what gives it away", kind = Kind.Quiet, small = true, icon = if (shown) R.drawable.ic_eye_off else R.drawable.ic_eye) { shown = !shown }
    }
    val names = v.list("aliases").texts() + if (shown) hidden else emptyList()
    if (names.isNotEmpty()) Text("Also called ${names.joinToString(", ")}", Modifier.padding(horizontal = Gap.edge).padding(top = 4.dp), ink.ink3, style = Type.small)
}

private fun out(m: Media) = m.raw.s("start_date").ifEmpty { "9999" }

@Composable
private fun Seen(l: List<Media>) {
    val n = l.count { Desk.mine[it.id]?.status in setOf("COMPLETED", "REPEATING", "CURRENT") }
    if (AniList.connected && l.isNotEmpty()) Text(if (n == 0) "You haven't seen any of these." else if (n == l.size) "You've seen all ${l.size}." else "You've seen $n of the ${l.size}.", Modifier.padding(horizontal = Gap.edge).padding(bottom = 6.dp), ink.ink3, style = Type.small)
}

@Composable
fun CharacterPage(e: Entry) {
    val l = e.load { again -> if (again) AniList.forget(); AniList.get("/anime/character/${e.arg}").asObj.also { v -> main { v.list("appearances").objs().forEach { Desk.meet(it.obj("media")) } } } }
    var lang by rememberSaveable { mutableStateOf("") }
    Page(l.value?.s("name") ?: "", actions = { l.value?.let { Doing(it, "character") } }) {
        val v = l.value ?: return@Page Await(l)
        val all = v.list("appearances").objs().sortedBy { out(Media(it.obj("media"))) }
        val langs = all.flatMap { a -> a.list("voices").objs().map { it.s("language") } }.filter { it.isNotEmpty() }.groupingBy { it }.eachCount().entries.sortedWith(compareBy({ it.key != "Japanese" }, { -it.value })).map { it.key }
        val on = lang.ifEmpty { langs.firstOrNull() ?: "" }
        Flow(null, busy = l.busy, again = l::again) {
            item { Column { Somebody(v, "character", listOf("Age" to v.s("age"), "Birthday" to dated(v.obj("birth")), "Gender" to v.s("gender"), "Blood type" to v.s("blood_type"))) } }
            item { Column { Life(v) } }
            val voices = all.flatMap { a -> a.list("voices").objs().filter { it.s("language") == on } }.distinctBy { it.s("id") }
            if (langs.isNotEmpty()) item {
                Column {
                    Heading("Voices")
                    if (langs.size > 1) Row(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = Gap.edge).padding(bottom = 14.dp), Arrangement.spacedBy(8.dp)) { langs.forEach { x -> Chip(x, x == on) { lang = x } } }
                    People(voices.map { Triple(it, it.s("dub_group").ifEmpty { it.s("notes") }, "person:${it.s("id")}") })
                }
            }
            if (all.isNotEmpty()) {
                item {
                    Column {
                        Heading("Appears in")
                        Seen(all.map { Media(it.obj("media")) })
                    }
                }
                items(all) { a ->
                    val m = Media(a.obj("media"))
                    val voice = a.list("voices").objs().firstOrNull { it.s("language") == on }?.s("name") ?: ""
                    TitleLine(m, listOf(Terms.plain(a.s("role")), m.whenOut, if (voice.isEmpty()) "" else "voiced by $voice").filter { it.isNotEmpty() }.joinToString(" · ")) { Mine(m) }
                }
            }
        }
    }
}

/** What a title is to you, small, at a line's end. */
@Composable
internal fun Mine(m: Media) = when (Desk.mine[m.id]?.status) {
    "COMPLETED" -> Glyph(R.drawable.ic_check, 15.dp, ink.moss, label = "Seen")
    "PLANNING" -> Glyph(R.drawable.ic_bookmark_fill, 14.dp, ink.ink3, label = "Planned")
    "CURRENT", "REPEATING" -> Glyph(R.drawable.ic_eye, 15.dp, ink.mist, label = "Watching")
    else -> {}
}

@Composable
fun PersonPage(e: Entry) {
    val l = e.load { again -> if (again) AniList.forget(); AniList.get("/anime/staff/${e.arg}").asObj }
    var side by rememberSaveable { mutableStateOf("") }
    Page(l.value?.s("name") ?: "", actions = { l.value?.let { Doing(it, "staff") } }) {
        val v = l.value ?: return@Page Await(l)
        val roles = v.list("roles").objs()
        val credits = v.list("credits").objs()
        val on = side.ifEmpty { if (roles.isNotEmpty()) "roles" else "credits" }
        val years = v.obj("years_active").let { y -> val a = y.i("start"); val b = y.i("end"); if (a == null) "" else if (b == null) "Since $a" else "$a to $b" }
        val died = dated(v.obj("death"))
        Flow(null, busy = l.busy, again = l::again) {
            item {
                val born = listOf(dated(v.obj("birth")), v.s("home_town")).filter { it.isNotEmpty() }.joinToString(", ")
                Column { Somebody(v, "staff", listOf("" to v.list("occupations").texts().joinToString(", "), "Born" to born, "Died" to died, "Age" to if (died.isEmpty()) v.s("age") else "", "Working" to years)) }
            }
            item { Column { Life(v) } }
            if (roles.isNotEmpty() && credits.isNotEmpty()) item {
                Row(Modifier.padding(horizontal = Gap.edge).padding(top = 26.dp, bottom = 8.dp), Arrangement.spacedBy(8.dp)) {
                    Chip("Voices", on == "roles", note = "${roles.size}") { side = "roles" }
                    Chip("Behind the scenes", on == "credits", note = "${credits.size}") { side = "credits" }
                }
            } else item { Heading(if (roles.isNotEmpty()) "Voices" else "Worked on") }
            if (on == "roles") {
                item { Seen(roles.map { Media(it.obj("media")) }) }
                items(roles) { r -> Part(r) }
            } else {
                item { Seen(credits.map { Media(it.obj("media")) }) }
                items(credits) { c -> val m = Media(c.obj("media")); TitleLine(m, listOf(c.list("roles").texts().joinToString(", "), m.whenOut).filter { it.isNotEmpty() }.joinToString(" · ")) { Mine(m) } }
            }
        }
    }
}

/** A part they played: the character, and the title it's in. */
@Composable
private fun Part(r: JsonObject) {
    val m = Media(r.obj("media"))
    val c = r.list("characters").objs().firstOrNull()
    Row(Modifier.fillMaxWidth().press { Nav.open(if (c != null) "character:${c.s("id")}" else "title:${m.id}") }.padding(horizontal = Gap.edge, vertical = 8.dp), Arrangement.spacedBy(14.dp), Alignment.CenterVertically) {
        Picture(c?.s("image") ?: m.cover, Modifier.width(52.dp).aspectRatio(0.76f), Sleeve, align = Alignment.TopCenter)
        Column(Modifier.weight(1f), Arrangement.spacedBy(3.dp)) {
            Text(r.list("characters").objs().joinToString(" and ") { it.s("name") }.ifEmpty { Terms.plain(r.s("role")) }, style = Type.strong, maxLines = 2)
            Text(listOf(m.title, m.year?.toString() ?: "").filter { it.isNotEmpty() }.joinToString(" · "), color = ink.ink3, style = Type.small, maxLines = 2)
        }
        Mine(m)
        Cover(m, Modifier.width(36.dp).press(Sleeve, label = m.title) { Nav.open("title:${m.id}") })
    }
}

@Composable
fun StudioPage(e: Entry) {
    var sort by rememberSaveable { mutableStateOf("newest") }
    var main by rememberSaveable { mutableStateOf(true) }
    val head = e.load { AniList.get("/anime/studio/${e.arg}", "sort" to "popular", "main" to 1).obj("studio") }
    val p = e.keep("works $sort $main") { paged(it, "/anime/studio/${e.arg}", "sort" to sort, "main" to if (main) 1 else null, key = Media::id) { x -> Desk.meet(Media(if (x.has("media")) x.obj("media") else x)) } }
    Page(head.value?.s("name") ?: "Studio", actions = { head.value?.let { Doing(it, "studio") } }) {
        Tiles(p, head = {
            val v = head.value
            Column(Modifier.padding(bottom = 4.dp), Arrangement.spacedBy(12.dp)) {
                Text(v?.s("name") ?: "", style = Type.h1)
                if (v != null) {
                    var liked by remember(v) { mutableStateOf(v.b("is_favourite")) }
                    Text(v.i("favourites")?.let { "A favourite of ${Fmt.many(it, "person", "people")}" } ?: "", color = ink.ink2, style = Type.small)
                    if (AniList.connected) Button(if (liked) "A favourite" else "Favourite", icon = if (liked) R.drawable.ic_heart_fill else R.drawable.ic_heart, kind = Kind.Line, small = true) {
                        liked = !liked
                        favourite("studio", v.i("id") ?: 0, v.s("name"), liked) { ok -> if (!ok) liked = !liked }
                    }
                }
                Row(Modifier.horizontalScroll(rememberScrollState()), Arrangement.spacedBy(8.dp)) {
                    listOf("newest" to "Newest", "popular" to "Best known", "score" to "Highest scored").forEach { (k, name) -> Chip(name, sort == k) { sort = k } }
                    Chip("Helped on too", !main) { main = !main }
                }
            }
        }, note = { it.whenOut }, foot = { if (sort == "score" && it.score > 0) "${it.score}%" else "" })
    }
}

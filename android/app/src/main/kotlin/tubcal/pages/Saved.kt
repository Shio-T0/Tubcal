// Everything you kept, from any room and from the computer: still to do, or done.
package tubcal.pages

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import kotlinx.serialization.json.JsonObject
import tubcal.R
import tubcal.core.Entry
import tubcal.core.Fmt
import tubcal.core.Modules
import tubcal.core.Say
import tubcal.core.Saved
import tubcal.core.i
import tubcal.core.obj
import tubcal.core.s
import tubcal.ui.Button
import tubcal.ui.Chip
import tubcal.ui.Empty
import tubcal.ui.Facts
import tubcal.ui.Field
import tubcal.ui.Flow
import tubcal.ui.Gap
import tubcal.ui.Glyph
import tubcal.ui.Kicker
import tubcal.ui.Kind
import tubcal.ui.Line
import tubcal.ui.Page
import tubcal.ui.Picture
import tubcal.ui.Round
import tubcal.ui.RoundButton
import tubcal.ui.Search
import tubcal.ui.Sheet
import tubcal.ui.Tab
import tubcal.ui.Tabs
import tubcal.ui.Title
import tubcal.ui.Type
import tubcal.ui.Window
import tubcal.ui.ink
import tubcal.ui.press

/** What a kept thing is, in the desktop's words (desktop/core/src/saved.rs). */
class What(val one: String, val many: String, val icon: Int, val tall: Boolean = false)

object Kept {
    private val kinds = mapOf(
        "video" to What("Video", "Videos", R.drawable.ic_play),
        "moment" to What("Moment", "Videos", R.drawable.ic_timer),
        "playlist" to What("Playlist", "Videos", R.drawable.ic_list_video),
        "ytchannel" to What("Channel", "Videos", R.drawable.ic_user),
        "anime" to What("Anime", "Anime", R.drawable.ic_tv, true),
        "episode" to What("Episode", "Anime", R.drawable.ic_tv),
        "character" to What("Character", "Anime", R.drawable.ic_user, true),
        "staff" to What("Person", "Anime", R.drawable.ic_user, true),
        "studio" to What("Studio", "Anime", R.drawable.ic_building),
        "thread" to What("Thread", "Anime", R.drawable.ic_message_square),
        "film" to What("Film", "Films & Series", R.drawable.ic_film, true),
        "series" to What("Series", "Films & Series", R.drawable.ic_film, true),
        "book" to What("Book", "Books", R.drawable.ic_book_open, true),
        "podcast" to What("Episode", "Podcasts", R.drawable.ic_waves),
        "article" to What("Article", "Articles", R.drawable.ic_newspaper),
        "story" to What("Story", "Elsewhere", R.drawable.ic_scroll_text),
        "post" to What("Post", "Elsewhere", R.drawable.ic_scroll_text),
        "repo" to What("Repository", "Elsewhere", R.drawable.ic_code),
        "release" to What("Release", "Elsewhere", R.drawable.ic_tag),
        "file" to What("File", "Elsewhere", R.drawable.ic_file_pen),
    )
    private val link = What("Link", "Elsewhere", R.drawable.ic_link)

    fun kind(x: JsonObject): String {
        val e = x.obj("extra")
        val k = e.s("kind")
        if (k.isNotEmpty()) return k
        return when (x.s("platform")) {
            "youtube" -> "video"
            "reddit" -> "post"
            "hackernews" -> "story"
            "anime" -> if (e.i("episode") != null) "episode" else "anime"
            "github" -> "repo"
            else -> "link"
        }
    }

    fun of(x: JsonObject): What = kinds[kind(x)] ?: link
    fun done(x: JsonObject) = (x.i("done_at") ?: 0) > 0

    /** Where it lives, else on the web. */
    fun open(x: JsonObject) {
        if (Modules.openSaved(x)) return
        if (Window.webAddress(x.s("url")) != null) Window.web(x.s("url")) else Say.bad("This was saved on the computer, and no module on this phone can open it.")
    }
}

@Composable
fun SavedPage(e: Entry) {
    var done by rememberSaveable { mutableStateOf(false) }
    var family by rememberSaveable { mutableStateOf("") }
    var words by rememberSaveable { mutableStateOf("") }
    var finding by rememberSaveable { mutableStateOf(false) }
    var on by remember { mutableStateOf<String?>(null) }
    val mine = Saved.items.filter { Kept.done(it) == done }
    val families = mine.groupingBy { Kept.of(it).many }.eachCount()
    val shown = mine.filter { x ->
        (family.isEmpty() || Kept.of(x).many == family || family !in families) &&
            words.trim().split(' ').all { w -> w.isEmpty() || listOf("title", "source", "author", "note").any { x.s(it).contains(w, true) } }
    }.let { if (done) it.sortedByDescending { x -> x.i("done_at") } else it }
    val groups = shown.groupBy { Fmt.dayLabel(if (done) it.i("done_at") ?: 0 else it.i("saved_at") ?: 0) }

    Page("Saved", actions = { RoundButton(R.drawable.ic_search, "Search Saved", lit = finding) { finding = !finding; words = "" } }) {
        Column(Modifier.fillMaxSize()) {
            Tabs(listOf(Tab("To do", mine.size.takeIf { !done && it > 0 }?.toString() ?: ""), Tab("Done")), if (done) 1 else 0) { done = it == 1 }
            Flow(e) {
                if (finding) item("find") { Search(words, { words = it }, "Titles, sources and notes", Modifier.padding(horizontal = Gap.edge).padding(top = 14.dp), open = true) }
                if (families.size > 1) item("families") {
                    Row(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = Gap.edge).padding(top = 14.dp), Arrangement.spacedBy(8.dp)) {
                        Chip("Everything", family !in families) { family = "" }
                        families.entries.sortedByDescending { it.value }.forEach { (f, n) -> Chip(f, family == f, note = "$n") { family = if (family == f) "" else f } }
                    }
                }
                if (shown.isEmpty()) item("none") {
                    if (words.isNotEmpty()) Empty("Nothing found", icon = R.drawable.ic_search)
                    else if (done) Empty("Nothing done yet", "Items you mark as done appear here.", R.drawable.ic_check_check)
                    else Empty("Nothing saved yet", "Tap the bookmark on anything to save it here.", R.drawable.ic_bookmark)
                }
                groups.forEach { (day, items) ->
                    item("day$day") { Kicker(day, Modifier.padding(horizontal = Gap.edge).padding(top = 24.dp, bottom = 4.dp).animateItem()) }
                    items(items, { it.s("id") }) { x -> Row(Modifier.animateItem()) { KeptRow(x, { on = x.s("id") }) { Kept.open(x) } } }
                }
            }
        }
    }
    Saved.items.find { it.s("id") == on }?.let { KeptSheet(it) { on = null } }
}

@Composable
private fun KeptRow(x: JsonObject, more: () -> Unit, does: () -> Unit) {
    val w = Kept.of(x)
    Row(Modifier.fillMaxWidth().press(long = more, does = does).padding(start = Gap.edge, end = 6.dp, top = 9.dp, bottom = 9.dp), Arrangement.spacedBy(14.dp), Alignment.CenterVertically) {
        Picture(x.s("thumbnail").takeIf { it.startsWith("http") }, if (w.tall) Modifier.width(46.dp).height(66.dp) else Modifier.width(92.dp).height(54.dp), RoundedCornerShape(Round.s)) {
            if (x.s("thumbnail").isEmpty()) Glyph(w.icon, 20.dp, ink.ink4, Modifier.align(Alignment.Center))
        }
        Column(Modifier.weight(1f), Arrangement.spacedBy(3.dp)) {
            Title(x.s("title"))
            Facts(w.one, x.s("source").ifEmpty { x.s("author") })
            if (x.s("note").isNotEmpty()) Text(x.s("note"), color = ink.ink2, style = Type.small, maxLines = 2)
        }
        RoundButton(R.drawable.ic_ellipsis, "More about ${x.s("title")}", does = more)
    }
}

@Composable
private fun KeptSheet(x: JsonObject, away: () -> Unit) = Sheet(away) { close ->
    val id = x.s("id")
    var note by remember(id) { mutableStateOf(x.s("note")) }
    // what was written stays, however the sheet is left
    DisposableEffect(id) {
        onDispose { if (note.trim() != x.s("note") && Saved.has(id)) Saved.change(id, "note" to note.trim()) }
    }
    Column(Modifier.imePadding().padding(horizontal = Gap.edge), Arrangement.spacedBy(6.dp)) {
        Kicker(Kept.of(x).one)
        Title(x.s("title"), Type.name, lines = 4)
        Facts(x.s("source").ifEmpty { x.s("author") }, "saved ${Fmt.ago(x.i("saved_at") ?: 0)}", lines = 2)
        Field(note, { note = it }, Modifier.padding(top = 10.dp), "Add a note", lines = 2)
    }
    Column(Modifier.padding(top = 10.dp)) {
        Line("Open", Kept.of(x).icon) { close { Kept.open(x) } }
        val done = Kept.done(x)
        Line(if (done) "Mark as not done" else "Mark done", if (done) R.drawable.ic_undo_2 else R.drawable.ic_check) { close { Saved.change(id, "done_at" to if (done) null else Fmt.now()) } }
        if (Window.webAddress(x.s("url")) != null) Line("Share", R.drawable.ic_share) { close { Window.share(x.s("url"), x.s("title")) } }
        Line("Remove from Saved", R.drawable.ic_trash_2) { close { Saved.toggle(x) } }
    }
}

/** The bookmark, anywhere. */
@Composable
fun SaveButton(item: JsonObject, modifier: Modifier = Modifier, tint: androidx.compose.ui.graphics.Color? = null, soft: Boolean = false) {
    val here = Saved.has(item.s("id"))
    RoundButton(if (here) R.drawable.ic_bookmark_fill else R.drawable.ic_bookmark, if (here) "Remove from Saved" else "Save", modifier, kind = if (soft) Kind.Soft else Kind.Quiet, tint = tint ?: if (here) ink.ink else null) { Saved.toggle(item) }
}

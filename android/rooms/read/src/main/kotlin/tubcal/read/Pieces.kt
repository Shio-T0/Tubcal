package tubcal.read

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import tubcal.R
import tubcal.core.*
import tubcal.ui.*
import tubcal.ui.Line

/** A book's corners: square at the spine. */
internal val Board = RoundedCornerShape(topStart = 2.dp, bottomStart = 2.dp, topEnd = 5.dp, bottomEnd = 5.dp)

private val day = listOf(0xFF59636E, 0xFF7A5A4C, 0xFF5F6B52, 0xFF7D6A45, 0xFF66587A, 0xFF4F5F63).map { Color(it) }
private val evening = listOf(0xFF3B3F45, 0xFF4A3B35, 0xFF3C4438, 0xFF463F30, 0xFF3F3848, 0xFF344043).map { Color(it) }

/** The cloth a book without a cover is bound in: always the same one for the same book. */
@Composable
private fun cloth(key: String): Color = (if (ink.dark) evening else day)[(key.encodeToByteArray().fold(7u) { a, b -> a * 31u + b.toUByte() } % 6u).toInt()]

/** A book's cover, with the crease beside its spine. One that has none is bound in cloth, its title on the front. */
@Composable
internal fun Cover(key: String, title: String, author: String, cover: String, modifier: Modifier = Modifier, large: Boolean = false, content: @Composable BoxScope.() -> Unit = {}) =
    Picture(cover, modifier.aspectRatio(0.7f), Board, referer = referer(cover), ground = if (cover.isEmpty()) cloth(key) else ink.sunken, label = null) {
        if (cover.isEmpty()) Column(Modifier.fillMaxSize().padding(start = if (large) 16.dp else 10.dp, end = if (large) 12.dp else 7.dp, top = if (large) 22.dp else 12.dp, bottom = 9.dp), Arrangement.SpaceBetween) {
            Title(title, if (large) Type.title.copy(fontSize = 18.sp, lineHeight = 23.sp) else Type.title.copy(fontSize = 12.sp, lineHeight = 15.sp), Color(0xFFEDE6D8), Modifier.weight(1f, false), lines = if (large) 6 else 5)
            Text(author, color = Color(0xA6EDE6D8), style = Type.tiny.copy(fontSize = if (large) 12.sp else 9.5.sp, lineHeight = 13.sp), maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        // where the front board bends
        Box(Modifier.fillMaxSize().drawBehind {
            val x = size.width * 0.035f
            drawRect(Brush.horizontalGradient(0f to Color(0x33FFFFFF), 0.4f to Color(0x00FFFFFF), 0.7f to Color(0x47000000), 1f to Color.Transparent, endX = x * 2.2f), size = Size(x * 2.2f, size.height))
        })
        content()
    }

@Composable
internal fun Cover(b: Book, modifier: Modifier = Modifier, large: Boolean = false, content: @Composable BoxScope.() -> Unit = {}) = Cover(b.key, b.title, b.author, b.cover, modifier, large) {
    if (b.fresh > 0) Box(Modifier.align(Alignment.TopEnd).padding(5.dp).background(Color(0xE0A8472E), CircleShape).padding(horizontal = 7.dp, vertical = 2.dp)) { Text("${b.fresh}", color = Color.White, style = Type.tiny.copy(fontWeight = FontWeight.W700)) }
    content()
}

/** The site a book is from, as a small seal. */
@Composable
internal fun Seal(text: String, modifier: Modifier = Modifier, size: Dp = 34.dp, on: Boolean = false) =
    Box(modifier.size(size).background(if (on) ink.paper else Color.Transparent, RoundedCornerShape(6.dp)).border(1.dp, if (on) ink.paper else ink.ruleStrong, RoundedCornerShape(6.dp)), Alignment.Center) {
        Text(text, color = if (on) ink.paperInk else ink.ink2, style = Type.title.copy(fontSize = (size.value * 0.4f).sp, lineHeight = (size.value * 0.5f).sp, fontWeight = FontWeight.W600))
    }

/** Books standing beside each other on a board. */
@Composable
internal fun OnShelf(books: List<Book>, wide: Dp = 104.dp, straight: Boolean = false, note: (Book) -> String = { it.note }) {
    val c = ink
    val d = wide / 0.7f
    LazyRow(
        Modifier.fillMaxWidth().drawBehind {
            // the board, and the shade under it
            val y = d.toPx()
            drawRect(c.ruleStrong, Offset(0f, y), Size(size.width, 3.dp.toPx()))
            drawRect(Brush.verticalGradient(listOf(c.shadow.copy(alpha = c.shadow.alpha * 0.35f), Color.Transparent), y + 3.dp.toPx(), y + 13.dp.toPx()), Offset(0f, y + 3.dp.toPx()), Size(size.width, 10.dp.toPx()))
        },
        contentPadding = PaddingValues(horizontal = Gap.edge), horizontalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        items(books, { it.key }) { b ->
            var held by remember { mutableStateOf(false) }
            Column(Modifier.width(wide).press(Board, long = { held = true }) { if (straight) b.on() else b.open() }) {
                Cover(b, Modifier.fillMaxWidth()) { if (b.progress > 0.01f) Progress(b.progress, Modifier.align(Alignment.BottomStart)) }
                Title(b.title, Type.title.copy(fontSize = 14.sp, lineHeight = 18.sp), modifier = Modifier.padding(top = 14.dp))
                val n = note(b)
                if (n.isNotEmpty()) Text(n, Modifier.padding(top = 2.dp), ink.ink3, style = Type.tiny, maxLines = 2, overflow = TextOverflow.Ellipsis)
            }
            if (held) Quick(b) { held = false }
        }
    }
}

/** Three covers side by side. */
@Composable
internal fun Wall(row: List<Book>) = Row(Modifier.fillMaxWidth().padding(horizontal = Gap.edge).padding(bottom = 22.dp), Arrangement.spacedBy(14.dp)) {
    row.forEach { b ->
        var held by remember { mutableStateOf(false) }
        Column(Modifier.weight(1f).press(Board, long = { held = true }) { b.open() }) {
            Cover(b, Modifier.fillMaxWidth())
            Title(b.title, Type.title.copy(fontSize = 14.sp, lineHeight = 18.sp), modifier = Modifier.padding(top = 9.dp))
            Text(b.note.ifEmpty { b.author.ifEmpty { b.line } }, Modifier.padding(top = 2.dp), if (b.kept) ink.ink2 else ink.ink3, style = Type.tiny, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        if (held) Quick(b) { held = false }
    }
    repeat(3 - row.size) { Spacer(Modifier.weight(1f)) }
}

/** A book in a list: its cover, what it is, a line or two of what it's about. */
@Composable
internal fun BookLine(b: Book, note: String = b.note, about: Boolean = false, straight: Boolean = false, rank: Int = 0) {
    var held by remember { mutableStateOf(false) }
    Row(Modifier.fillMaxWidth().press(long = { held = true }) { if (straight) b.on() else b.open() }.padding(horizontal = Gap.edge, vertical = 10.dp), Arrangement.spacedBy(16.dp)) {
        Cover(b, Modifier.width(if (about) 72.dp else 54.dp))
        Column(Modifier.weight(1f).align(if (about) Alignment.Top else Alignment.CenterVertically), Arrangement.spacedBy(4.dp)) {
            if (rank > 0) Kicker("$rank")
            Title(b.title, Type.title.copy(fontSize = 16.5.sp, lineHeight = 21.sp), lines = if (about) 3 else 2)
            Facts(b.author, if (about) null else b.site)
            if (note.isNotEmpty()) Text(note, color = if (b.kept) ink.ink2 else ink.ink3, style = Type.small, maxLines = 2, overflow = TextOverflow.Ellipsis)
            if (about && b.line.isNotEmpty()) Text(b.line, color = ink.ink3, style = Type.small, maxLines = 1, overflow = TextOverflow.Ellipsis)
            if (about && b.summary.isNotEmpty()) Text(b.summary.replace(Regex("\\s+"), " "), Modifier.padding(top = 2.dp), ink.ink2, style = Type.small, maxLines = 3, overflow = TextOverflow.Ellipsis)
            if (!about && b.progress > 0.01f) Progress(b.progress, Modifier.padding(top = 4.dp), ink.ink2, ink.rule, 2.dp)
        }
    }
    if (held) Quick(b) { held = false }
}

/** A book held: what you can do with it from where it is. */
@Composable
private fun Quick(b: Book, away: () -> Unit) = Sheet(away) { close ->
    SheetTitle(b.title, b.origin, b.author)
    if (b.chapter.isNotEmpty()) Line("Continue reading", R.drawable.ic_book_open, b.note) { close { b.on() } }
    Line("Contents", R.drawable.ic_list) { close { b.open() } }
    if (!b.key.startsWith("anilist:")) {
        if (b.kept) Line("Remove from your desk", R.drawable.ic_x, "This also clears your place in it.") { close { Desk.keep(b.key, false) } }
    }
    if (b.cover.isNotEmpty()) Line("View cover", R.drawable.ic_image) { close { Viewer.show(b.cover, b.title, referer(b.cover)) } }
}

/** On the Today page: the books with something new in them. */
@Composable
internal fun TodayShelf(books: List<Book>) = Column {
    tubcal.pages.RoomHead("read", if (books.size == 1) "1 book with new chapters" else "${books.size} books with new chapters")
    OnShelf(books, 92.dp) { if (it.fresh == 1) "1 new chapter" else "${it.fresh} new chapters" }
}

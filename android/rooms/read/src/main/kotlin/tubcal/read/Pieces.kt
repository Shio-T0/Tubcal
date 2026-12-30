// The room's pieces: a title's cover, and the shelves, walls and lines they stand in.
package tubcal.read

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import tubcal.R
import tubcal.core.*
import tubcal.ui.*
import tubcal.ui.Line
import tubcal.ui.Sheet

/** A book's corners. */
internal val Board = RoundedCornerShape(3.dp)

private val day = listOf(0xFF59636E, 0xFF7A5A4C, 0xFF5F6B52, 0xFF7D6A45, 0xFF66587A, 0xFF4F5F63).map { Color(it) }
private val evening = listOf(0xFF3B3F45, 0xFF4A3B35, 0xFF3C4438, 0xFF463F30, 0xFF3F3848, 0xFF344043).map { Color(it) }

/** The cloth a title without a cover is bound in: always the same one for the same title. */
@Composable
private fun cloth(key: String): Color = (if (ink.dark) evening else day)[(key.encodeToByteArray().fold(7u) { a, b -> a * 31u + b.toUByte() } % 6u).toInt()]

/** A cover, with the shade beside its spine. A title that has none is bound in cloth, its name on the front. */
@Composable
internal fun Cover(key: String, title: String, author: String, cover: String, modifier: Modifier = Modifier, large: Boolean = false, content: @Composable BoxScope.() -> Unit = {}) =
    Picture(cover, modifier.aspectRatio(0.68f), Board, ground = if (cover.isEmpty()) cloth(key) else ink.sunken, label = null) {
        if (cover.isEmpty()) Column(Modifier.fillMaxSize().padding(start = if (large) 16.dp else 10.dp, end = if (large) 12.dp else 7.dp, top = if (large) 22.dp else 12.dp, bottom = 9.dp), Arrangement.SpaceBetween) {
            Title(title, if (large) Type.title.copy(fontSize = 18.sp, lineHeight = 23.sp) else Type.title.copy(fontSize = 12.sp, lineHeight = 15.sp), Color(0xFFEDE6D8), Modifier.weight(1f, false), lines = if (large) 6 else 5)
            Text(author, color = Color(0xA6EDE6D8), style = Type.tiny.copy(fontSize = if (large) 12.sp else 9.5.sp, lineHeight = 13.sp), maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        Box(Modifier.fillMaxSize().drawBehind {
            val x = size.width * 0.05f
            drawRect(Brush.horizontalGradient(0f to Color(0x40000000), 1f to Color.Transparent, endX = x), size = Size(x, size.height))
        })
        content()
    }

@Composable
internal fun Cover(b: Book, modifier: Modifier = Modifier, large: Boolean = false, content: @Composable BoxScope.() -> Unit = {}) = Cover(b.key, b.title, b.author, b.cover, modifier, large) {
    if (b.fresh > 0) Text(
        "${b.fresh} new", Modifier.align(Alignment.TopEnd).padding(5.dp).background(Color(0xE8A8472E), RoundedCornerShape(3.dp)).padding(horizontal = 6.dp, vertical = 1.dp), Color.White,
        style = Type.tiny.copy(fontWeight = FontWeight.W600, fontSize = 11.sp),
    )
    if (b.progress > 0.01f) Progress(b.progress, Modifier.align(Alignment.BottomStart))
    content()
}

/** A title under its cover: its name, and what's to say of it here. */
@Composable
internal fun Tile(b: Book, modifier: Modifier = Modifier, straight: Boolean = false, note: String = b.note.ifEmpty { b.line.ifEmpty { b.author } }) {
    var held by remember { mutableStateOf(false) }
    Column(modifier.press(Board, long = { held = true }) { if (straight) b.on() else b.open() }) {
        Cover(b, Modifier.fillMaxWidth())
        Title(b.title, Type.title.copy(fontSize = 14.sp, lineHeight = 18.sp), modifier = Modifier.padding(top = 9.dp))
        if (note.isNotEmpty()) Text(note, Modifier.padding(top = 2.dp), ink.ink3, style = Type.tiny, maxLines = 2, overflow = TextOverflow.Ellipsis)
    }
    if (held) Quick(b) { held = false }
}

/** How narrow a cover may be: its name has to fit under it. */
@Composable
internal fun least(): Dp = if (LocalDensity.current.fontScale > 1.15f) 124.dp else 96.dp

/** Titles in a row that goes on sideways. */
@Composable
internal fun OnShelf(books: List<Book>, wide: Dp = 104.dp, straight: Boolean = false, note: (Book) -> String = { it.note }) =
    LazyRow(contentPadding = PaddingValues(horizontal = Gap.edge), horizontalArrangement = Arrangement.spacedBy(14.dp)) {
        items(books, { it.key }) { b -> Tile(b, Modifier.width(wide), straight, note(b)) }
    }

/** A title in a list. */
@Composable
internal fun BookLine(b: Book, note: String = b.note, straight: Boolean = false) {
    var held by remember { mutableStateOf(false) }
    Row(Modifier.fillMaxWidth().press(long = { held = true }) { if (straight) b.on() else b.open() }.padding(horizontal = Gap.edge, vertical = 10.dp), Arrangement.spacedBy(16.dp), Alignment.CenterVertically) {
        Cover(b.key, b.title, b.author, b.cover, Modifier.width(52.dp))
        Column(Modifier.weight(1f), Arrangement.spacedBy(4.dp)) {
            Title(b.title, Type.title.copy(fontSize = 16.5.sp, lineHeight = 21.sp))
            if (note.isNotEmpty()) Text(note, color = ink.ink3, style = Type.small, maxLines = 2, overflow = TextOverflow.Ellipsis)
            if (b.progress > 0.01f) Progress(b.progress, Modifier.padding(top = 4.dp), ink.ink2, ink.rule, 2.dp)
        }
        if (b.fresh > 0) Pill("${b.fresh} new")
    }
    if (held) Quick(b) { held = false }
}

/** A title held: what you can do with it from where it is. */
@Composable
private fun Quick(b: Book, away: () -> Unit) = Sheet(away) { close ->
    SheetTitle(b.title, note = b.author)
    if (b.chapter.isNotEmpty()) Line("Continue reading", R.drawable.ic_book_open, b.note) { close { b.on() } }
    Line("Open its page", R.drawable.ic_list) { close { b.open() } }
    if (b.kept) Line("Remove from your desk", R.drawable.ic_x, "This also clears your place in it.") { close { Desk.keep(b.key, false) } }
    if (b.cover.isNotEmpty()) Line("View cover", R.drawable.ic_image) { close { viewCover(b.cover, b.title) } }
}

/** On the Today page: the titles with something new in them. */
@Composable
internal fun TodayShelf(books: List<Book>) = Column {
    tubcal.pages.RoomHead("read", if (books.size == 1) "1 title with new chapters" else "${books.size} titles with new chapters")
    OnShelf(books, 92.dp) { fresh(it.fresh) }
}

internal fun fresh(n: Int) = if (n == 1) "1 new chapter" else "$n new chapters"

/** What a list left out, and where that's set. */
internal fun left(n: Int) = if (n == 1) "One title for adults is left out (Settings → Read)." else "$n titles for adults are left out (Settings → Read)."

/** Covers to come. */
@Composable
internal fun Ghosts() = Column(verticalArrangement = Arrangement.spacedBy(22.dp)) {
    repeat(2) {
        Row(horizontalArrangement = Arrangement.spacedBy(14.dp)) {
            repeat(3) {
                Column(Modifier.weight(1f), Arrangement.spacedBy(9.dp)) {
                    Ghost(Modifier.fillMaxWidth().aspectRatio(0.68f), Board)
                    Ghost(Modifier.fillMaxWidth(0.8f).height(14.dp))
                }
            }
        }
    }
}

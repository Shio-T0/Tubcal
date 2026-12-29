// What the room's pages are made of: stills with a band of paper beside them, posters,
// and the lists of streams and episodes.
package tubcal.films

import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.blur
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.setProgress
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlin.math.ceil
import kotlin.math.roundToInt
import tubcal.R
import tubcal.core.Fmt
import tubcal.core.Load
import tubcal.core.Nav
import tubcal.player.Few
import tubcal.ui.Breathing
import tubcal.ui.Button
import tubcal.ui.Face
import tubcal.ui.Gap
import tubcal.ui.Glyph
import tubcal.ui.Kind
import tubcal.ui.Line
import tubcal.ui.Picture
import tubcal.ui.Progress
import tubcal.ui.Stage
import tubcal.ui.Title
import tubcal.ui.Trouble
import tubcal.ui.Type
import tubcal.ui.Window
import tubcal.ui.ink
import tubcal.ui.press

internal val Square = RoundedCornerShape(3.dp)

/** A picture in a dark frame. A poster in a wide one ("wide:…") stands on a blurred copy of itself. */
@Composable
internal fun Frame(url: String, modifier: Modifier = Modifier, shape: Shape = Square, content: @Composable BoxScope.() -> Unit = {}) {
    val poster = url.startsWith("wide:")
    val at = url.removePrefix("wide:")
    Picture(at, modifier, shape, align = if (poster) Alignment.Center else Alignment.TopCenter, ground = Stage.back) {
        if (poster && at.isNotEmpty()) {
            Picture(at, Modifier.matchParentSize().blur(28.dp), RoundedCornerShape(0.dp))
            Box(Modifier.matchParentSize().background(Color(0x73000000)))
            Picture(at, Modifier.matchParentSize().padding(vertical = 12.dp), RoundedCornerShape(0.dp), ContentScale.Fit, ground = Color.Transparent)
        }
        content()
    }
}

/**
 * The large still, with a band of paper down its side like the one around a Japanese
 * book: the year, how long it is, its score, and at its foot what it is (映画, a film;
 * 番組, a series).
 */
@Composable
internal fun Still(url: String, band: List<String>, series: Boolean, modifier: Modifier = Modifier) {
    val c = ink
    val strip = 78.dp
    Box(modifier.fillMaxWidth()) {
        Frame(url, Modifier.matchParentSize().padding(start = strip), RoundedCornerShape(0.dp))
        Column(
            Modifier.width(strip).heightIn(min = 216.dp).background(c.paper).drawBehind {
                // the edge of the paper
                drawRect(c.paperRule, Offset(size.width - 5.dp.toPx(), 0f), Size(1.dp.toPx(), size.height))
            }.padding(start = 9.dp, end = 13.dp, top = 20.dp, bottom = 16.dp),
            Arrangement.SpaceBetween, Alignment.CenterHorizontally,
        ) {
            Column(Modifier.padding(bottom = 18.dp), Arrangement.spacedBy(10.dp), Alignment.CenterHorizontally) {
                band.forEachIndexed { i, line ->
                    if (i == 0) Text(line, color = c.paperInk, style = Type.h3.copy(fontSize = 19.sp, lineHeight = 23.sp), maxLines = 1, softWrap = false)
                    else Text(line, color = c.paperInk2, style = Type.tiny, textAlign = TextAlign.Center)
                }
            }
            Column(Modifier.clearAndSetSemantics { contentDescription = if (series) "Series" else "Film" }, horizontalAlignment = Alignment.CenterHorizontally) {
                (if (series) "番組" else "映画").forEach { Text("$it", color = c.paperInk, style = Type.h3.copy(fontFamily = Face.serifOf("映"), localeList = Face.japanese, lineHeight = 25.sp)) }
            }
        }
    }
}

/** A poster and its two lines. Held, it goes on To watch or comes off. */
@Composable
internal fun Sleeve(c: Card, modifier: Modifier = Modifier) {
    val seen = c.key in Mine.seen
    val part = Mine.places[c.key] ?: 0f
    Column(modifier.press(Square, long = { Mine.list(c.key) }) { Nav.open("film:${c.key}") }, Arrangement.spacedBy(8.dp)) {
        Picture(c.poster, Modifier.fillMaxWidth().aspectRatio(2f / 3f), Square, ground = Stage.back) {
            // its name, for when there's no picture
            if (c.poster.isEmpty()) Text(
                c.title, Modifier.align(Alignment.Center).padding(10.dp), Stage.ink2, style = Type.title.copy(fontFamily = Face.serifOf(c.title), fontSize = 14.sp, lineHeight = 18.sp), textAlign = TextAlign.Center, maxLines = 6, overflow = TextOverflow.Ellipsis,
            )
            if (seen) {
                Box(Modifier.matchParentSize().background(Color(0x66000000)))
                Box(Modifier.align(Alignment.BottomStart).padding(7.dp).background(Color(0xA0000000), RoundedCornerShape(50)).padding(5.dp)) { Glyph(R.drawable.ic_check, 12.dp, Color.White, label = "Watched") }
            } else if (part > 0) Progress(part, Modifier.align(Alignment.BottomStart))
        }
        Column(verticalArrangement = Arrangement.spacedBy(1.dp)) {
            Text(c.title, color = if (seen) ink.ink2 else ink.ink, style = Type.small, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(c.line, color = ink.ink3, style = Type.tiny, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
    }
}

/** Posters beside each other. */
@Composable
internal fun Shelf(all: List<Card>) = LazyRow(contentPadding = PaddingValues(horizontal = Gap.edge), horizontalArrangement = Arrangement.spacedBy(14.dp)) {
    items(all, { it.key }) { Sleeve(it, Modifier.width(112.dp)) }
}

/** Something to go on with: a still, how far you are, and what's left. The words open its page. */
@Composable
internal fun Going(c: Card, modifier: Modifier = Modifier) = Column(modifier, Arrangement.spacedBy(2.dp)) {
    Frame(c.still, Modifier.fillMaxWidth().aspectRatio(16f / 9f).press(Square, label = "Play ${c.title}") { Films.play(c, c.plays) }) {
        Box(Modifier.align(Alignment.Center).background(Color(0x8C000000), RoundedCornerShape(50)).padding(12.dp)) { Glyph(R.drawable.ic_play_fill, 16.dp, Color.White) }
        Mine.places[c.plays]?.let { Progress(it, Modifier.align(Alignment.BottomStart)) }
    }
    Column(Modifier.fillMaxWidth().press(Square, label = "Open") { Nav.open("film:${c.key}") }.padding(top = 7.dp, bottom = 4.dp), Arrangement.spacedBy(1.dp)) {
        Text(c.title, color = ink.ink, style = Type.small, maxLines = 1, overflow = TextOverflow.Ellipsis)
        Text(listOf(c.label.ifEmpty { c.year }, if (c.left > 0) Fmt.left(c.left) else "").filter { it.isNotEmpty() }.joinToString(", "), color = ink.ink3, style = Type.tiny, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

/** A title on one line. */
@Composable
internal fun TitleRow(c: Card) = Row(
    Modifier.fillMaxWidth().press(long = { Mine.list(c.key) }) { Nav.open("film:${c.key}") }.padding(horizontal = Gap.edge, vertical = 9.dp), Arrangement.spacedBy(14.dp), Alignment.CenterVertically,
) {
    Picture(c.poster, Modifier.width(46.dp).aspectRatio(2f / 3f), Square, ground = Stage.back)
    Column(Modifier.weight(1f), Arrangement.spacedBy(3.dp)) {
        Title(c.title, Type.title)
        if (c.line.isNotEmpty()) Text(c.line, color = ink.ink3, style = Type.small)
    }
    if (c.key in Mine.seen) Glyph(R.drawable.ic_check, 16.dp, ink.moss, label = "Watched")
    else if (c.key in Mine.listed) Glyph(R.drawable.ic_bookmark_fill, 14.dp, ink.ink3, label = "On To watch")
}

// ── episodes ────────────────────────────────────────────────────────────────

/** An episode on one line. What's pressed: its own sheet on a page, playing it in the player. */
@Composable
internal fun EpisodeRow(e: Episode, playing: Boolean = false, does: () -> Unit) = Row(
    Modifier.fillMaxWidth().background(if (playing) ink.panel2 else Color.Transparent).press(on = !playing, does = does).padding(horizontal = Gap.edge, vertical = 12.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
) {
    Text("${e.n}", Modifier.width(32.dp), if (playing || e.next) ink.shu else ink.ink3, style = Type.h3.copy(fontSize = 18.sp), maxLines = 1, softWrap = false)
    Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
        Text(e.title, color = if (!e.out || e.watched && !playing) ink.ink3 else ink.ink, style = Type.body, maxLines = 2, overflow = TextOverflow.Ellipsis)
        if (e.`when`.isNotEmpty()) Text(e.`when`, color = ink.ink3, style = Type.tiny)
        if (e.part > 0) Progress(e.part, Modifier.padding(top = 5.dp).width(96.dp), ink.ink2, ink.rule, 2.dp)
    }
    if (playing) Text("Playing", color = ink.shu, style = Type.tiny)
    else if (e.watched) Glyph(R.drawable.ic_check, 15.dp, ink.moss, label = "Watched")
}

internal fun season(n: Long) = if (n == 0L) "Specials" else "Season $n"

// ── streams, by where they come from ────────────────────────────────────────

/** Every way to watch it: the add-ons (and your files, and the Archive), one open at a time. */
@Composable
internal fun StreamList(plays: String, load: Load<Ways>, on: String = "", pick: (Way) -> Unit) = Column {
    val w = load.value
    if (w == null) {
        if (load.trouble != null) Trouble(load.trouble!!, Modifier.padding(horizontal = Gap.edge, vertical = 8.dp), does = load::again)
        else Breathing("Asking your add-ons", Modifier.padding(horizontal = Gap.edge, vertical = 16.dp))
        return@Column
    }
    var open by rememberSaveable(plays) { mutableStateOf<String?>(null) }
    val shown = open ?: w.sources.find { s -> s.lines.any { it.key == on } }?.key ?: w.sources.firstOrNull()?.key
    if (w.why.isNotEmpty()) Text(w.why, Modifier.padding(horizontal = Gap.edge, vertical = 8.dp), ink.ink2, style = Type.small)
    if (w.peers) Text(PEERS, Modifier.padding(horizontal = Gap.edge).padding(bottom = 6.dp), ink.ink3, style = Type.small)
    w.sources.forEach { s ->
        tubcal.player.Place(s.name, s.lines.size, s.key == shown) { open = if (s.key == shown) "" else s.key }
        if (s.key == shown) Few(s.lines, "$plays ${s.key}", { it.key == on }) { WayRow(it, it.key == on) { pick(it) } }
    }
    w.elsewhere.forEach { x -> Line(x.name, R.drawable.ic_external_link, "Opens in your browser") { Window.web(x.url) } }
    Button(if (load.busy) "Asking your add-ons" else "Look again", Modifier.padding(horizontal = 6.dp, vertical = 4.dp), kind = Kind.Quiet, small = true, on = !load.busy) { load.again() }
}

@Composable
private fun WayRow(w: Way, on: Boolean, does: () -> Unit) = Row(
    Modifier.fillMaxWidth().background(if (on) ink.panel2 else Color.Transparent).press(on = !on, does = does).padding(horizontal = Gap.edge, vertical = 10.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
) {
    Text(w.quality, Modifier.width(56.dp), if (on) ink.ink else ink.ink2, style = Type.strong, maxLines = 1, softWrap = false)
    Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
        if (w.words.isNotEmpty()) Text(w.words, color = ink.ink, style = Type.small, maxLines = 2, overflow = TextOverflow.Ellipsis)
        val facts = listOf(if (w.p2p) "P2P" else "", w.facts).filter { it.isNotEmpty() }.joinToString(", ")
        if (facts.isNotEmpty()) Text(facts, color = ink.ink3, style = Type.tiny)
    }
    if (on) Glyph(R.drawable.ic_check, 16.dp, ink.ink, label = "Playing")
}

// ── your rating ─────────────────────────────────────────────────────────────

internal fun starred(v: Double) = (v / 2).let { if (it % 1.0 == 0.0) "${it.toInt()} of 5" else "$it of 5" }

/** Five stars, by halves: 1 to 10. With `rated` they can be set. */
@Composable
internal fun Stars(value: Double, size: Dp = 16.dp, modifier: Modifier = Modifier, rated: ((Double) -> Unit)? = null) {
    val m = if (rated == null) modifier.semantics { contentDescription = starred(value) } else modifier
        .semantics {
            contentDescription = "Your rating"
            progressBarRangeInfo = ProgressBarRangeInfo(value.toFloat(), 0f..10f, 9)
            setProgress { rated(it.roundToInt().toDouble()); true }
        }
        .pointerInput(Unit) { detectTapGestures { rated(ceil(it.x / this.size.width * 10).toDouble().coerceIn(1.0, 10.0)) } }
    Row(m, Arrangement.spacedBy(size / 4)) {
        for (n in 1..5) {
            val part = ((value - (n - 1) * 2) / 2).coerceIn(0.0, 1.0).toFloat()
            Box(Modifier.size(size)) {
                Glyph(R.drawable.ic_star_fill, size, ink.ruleStrong)
                if (part > 0) Glyph(R.drawable.ic_star_fill, size, ink.gold, Modifier.drawWithContent { clipRect(right = this.size.width * part) { this@drawWithContent.drawContent() } })
            }
        }
    }
}

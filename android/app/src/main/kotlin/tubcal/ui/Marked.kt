// Words with bold, italics, links and lists, as the desktop's code writes them
// (desktop/core/src/blocks.rs and rich.rs): every character that came from outside is
// escaped there, so what's marked here was marked by Tubcal.
package tubcal.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import coil3.compose.AsyncImage
import kotlinx.serialization.json.JsonObject
import tubcal.R
import tubcal.core.int
import tubcal.core.s

object Marked {
    /** One line's marks. `link` is told where a press goes. */
    fun line(md: String, tint: Color, link: (String) -> Unit): AnnotatedString = buildAnnotatedString {
        var bold = false
        var italic = false
        var struck = false
        var under = false
        var tinted = false
        var i = 0
        fun put(c: String, code: Boolean = false) {
            val from = length
            append(c)
            if (bold || italic || code || struck || under || tinted) addStyle(
                SpanStyle(
                    fontWeight = if (bold) FontWeight.W700 else null, fontStyle = if (italic) FontStyle.Italic else null,
                    fontFamily = if (code) Face.mono else null, fontSize = if (code) 0.88.em else androidx.compose.ui.unit.TextUnit.Unspecified,
                    textDecoration = if (struck) TextDecoration.LineThrough else if (under) TextDecoration.Underline else null, color = if (tinted) tint else Color.Unspecified,
                ), from, length,
            )
        }
        while (i < md.length) {
            val c = md[i]
            when {
                c == '\\' && i + 1 < md.length -> {
                    put(md[i + 1].toString())
                    i += 2
                }
                // a character that isn't a mark always comes with a backslash
                c == '*' || c == '_' -> {
                    val n = md.substring(i).takeWhile { it == c }.length
                    if (n >= 2) bold = !bold
                    if (n % 2 == 1) italic = !italic
                    i += n
                }
                c == '~' && md.startsWith("~~", i) -> {
                    struck = !struck
                    i += 2
                }
                c == '<' && Regex("^</?(u|font)( [^>]*)?>").find(md.substring(i, minOf(md.length, i + 40))) != null -> {
                    val end = md.indexOf('>', i)
                    val on = md[i + 1] != '/'
                    if (md[if (on) i + 1 else i + 2] == 'u') under = on else tinted = on
                    i = end + 1
                }
                c == '`' -> {
                    val end = md.indexOf('`', i + 1)
                    if (end < 0) put("`").also { i++ } else {
                        put(md.substring(i + 1, end), code = true)
                        i = end + 1
                    }
                }
                c == '[' -> {
                    val close = closing(md, i, ']')
                    val end = if (close > 0 && md.getOrNull(close + 1) == '(') md.indexOf(')', close + 2) else -1
                    if (end < 0) put("[").also { i++ } else {
                        val to = md.substring(close + 2, end)
                        val inner = line(md.substring(i + 1, close), tint, link)
                        pushLink(LinkAnnotation.Clickable(to, TextLinkStyles(SpanStyle(tint, textDecoration = TextDecoration.Underline)), { link(to) }))
                        append(inner)
                        pop()
                        i = end + 1
                    }
                }
                else -> {
                    var j = i
                    while (j < md.length && md[j] !in "\\*_~`[<") j++
                    if (j == i) j++
                    put(md.substring(i, j))
                    i = j
                }
            }
        }
    }

    private fun closing(s: String, from: Int, c: Char): Int {
        var i = from + 1
        while (i < s.length) {
            if (s[i] == '\\') i++ else if (s[i] == c) return i
            i++
        }
        return -1
    }

    class Item(val depth: Int, val mark: String, val words: String)

    private val bullet = Regex("^( *)([-•]|\\d+[.)]) (.*)$")

    /** The lines of a list, or null when it isn't one. */
    fun list(md: String): List<Item>? {
        if (bullet.matchEntire(md.lineSequence().first()) == null) return null
        val out = mutableListOf<Item>()
        for (l in md.lines()) {
            val m = bullet.matchEntire(l)
            if (m != null) out += Item(m.groupValues[1].length / 2, if (m.groupValues[2][0].isDigit()) m.groupValues[2] else "•", m.groupValues[3])
            else if (out.isNotEmpty()) out[out.lastIndex] = out.last().let { Item(it.depth, it.mark, it.words + "\n" + l.trim()) }
        }
        return out
    }
}

/** A block of marked words: a paragraph, or a list with its marks hanging. */
@Composable
fun MarkedText(md: String, style: TextStyle, modifier: Modifier = Modifier, color: Color = LocalContentColor.current, tint: Color = ink.shu, lines: Int = Int.MAX_VALUE, link: (String) -> Unit = Window::follow) {
    val list = remember(md) { Marked.list(md) }
    if (list == null) return Text(remember(md, tint) { Marked.line(md, tint, link) }, modifier, color, style = style, maxLines = lines, overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis)
    Column(modifier, Arrangement.spacedBy((style.lineHeight.value * 0.28f).dp)) {
        list.forEach { x ->
            Row(Modifier.padding(start = (x.depth * 18).dp)) {
                Text(x.mark, Modifier.widthIn(min = 22.dp), ink.ink3, style = style)
                Text(remember(x, tint) { Marked.line(x.words, tint, link) }, Modifier.weight(1f), color, style = style)
            }
        }
    }
}

/** One block of an article, a mail or a message (desktop's `Block`, as JSON). */
@Composable
fun BlockView(b: JsonObject, size: Float = 1f, serif: Boolean = true, link: (String) -> Unit = Window::follow, picture: ((String) -> Unit)? = { Viewer.show(it) }, video: ((String) -> Unit)? = null) {
    val base = if (serif) Type.reading else Type.body
    val text = base.copy(fontSize = base.fontSize * size, lineHeight = base.lineHeight * size)
    val gap = Modifier.padding(horizontal = Gap.edge)
    when (b.s("k")) {
        "Text" -> MarkedText(b.s("md"), text, gap.padding(vertical = 9.dp), link = link)
        "Head" -> Text(b.s("text"), gap.padding(top = 24.dp, bottom = 6.dp), style = (if (b.int("level") <= 2) Type.h3 else Type.strong.copy(fontSize = 18.sp)).let { it.copy(fontSize = it.fontSize * size, lineHeight = it.lineHeight * size) })
        "Quote" -> Row(gap.padding(vertical = 10.dp).height(IntrinsicSize.Min), Arrangement.spacedBy(16.dp)) {
            Box(Modifier.width(2.dp).fillMaxHeight().background(ink.ruleStrong))
            MarkedText(b.s("md"), text.copy(fontStyle = if (serif) FontStyle.Italic else null), Modifier.weight(1f).padding(vertical = 2.dp), ink.ink2, link = link)
        }
        "Code" -> Box(gap.padding(vertical = 10.dp).fillMaxWidth().clip(RoundedCornerShape(Round.m)).background(ink.sunken).border(1.dp, ink.rule, RoundedCornerShape(Round.m)).horizontalScroll(rememberScrollState()).padding(14.dp)) {
            Text(b.s("text"), color = ink.ink, style = Type.small.copy(fontFamily = Face.mono, fontSize = 12.5.sp * size), softWrap = false)
        }
        "Picture" -> {
            var there by remember(b) { mutableStateOf(true) }
            val c = LocalContext.current
            if (there) Column(Modifier.padding(vertical = 14.dp)) {
                AsyncImage(
                    remember(b) { picture(c, b.s("url")) }, b.s("caption").ifEmpty { "Picture" },
                    Modifier.fillMaxWidth().heightIn(min = 40.dp, max = 640.dp).background(ink.sunken).then(if (picture != null) Modifier.press { picture(b.s("url")) } else Modifier),
                    contentScale = ContentScale.FillWidth, onError = { there = false },
                )
                if (b.s("caption").isNotEmpty()) Text(b.s("caption"), gap.padding(top = 9.dp), ink.ink3, style = Type.small)
            }
        }
        "Video" -> Picture("https://i.ytimg.com/vi/${b.s("id")}/hqdefault.jpg", gap.padding(vertical = 14.dp).fillMaxWidth().aspectRatio(16f / 9f).press(RoundedCornerShape(Round.m), label = "Play") { video?.invoke(b.s("id")) ?: Window.follow("https://www.youtube.com/watch?v=${b.s("id")}") }) {
            Box(Modifier.align(Alignment.Center).size(54.dp).background(Color(0xA6000000), CircleShape), Alignment.Center) { Glyph(R.drawable.ic_play_fill, 20.dp, Color.White) }
        }
        "Rule" -> Box(gap.padding(vertical = 22.dp).fillMaxWidth(), Alignment.Center) { Box(Modifier.width(72.dp).height(1.dp).background(ink.ruleStrong)) }
    }
}

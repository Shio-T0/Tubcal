package tubcal.videos

import android.text.Spanned
import android.text.style.URLSpan
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.text.HtmlCompat
import kotlinx.coroutines.CoroutineScope
import kotlinx.serialization.json.JsonObject
import org.schabi.newpipe.extractor.comments.CommentsInfoItem
import org.schabi.newpipe.extractor.stream.Description
import org.schabi.newpipe.extractor.stream.StreamInfo
import tubcal.R
import tubcal.core.Fmt
import tubcal.core.Nav
import tubcal.core.Pages
import tubcal.core.i
import tubcal.core.s
import tubcal.pages.SaveButton
import tubcal.player.Engine
import tubcal.player.Play
import tubcal.player.Stage
import tubcal.player.Stream
import tubcal.ui.Breathing
import tubcal.ui.Button
import tubcal.ui.Face
import tubcal.ui.Facts
import tubcal.ui.Gap
import tubcal.ui.Glyph
import tubcal.ui.Heading
import tubcal.ui.Kind
import tubcal.ui.More
import tubcal.ui.Pill
import tubcal.ui.Round
import tubcal.ui.Rule
import tubcal.ui.Tab
import tubcal.ui.Tabs
import tubcal.ui.Title
import tubcal.ui.Trouble
import tubcal.ui.Type
import tubcal.ui.Window
import tubcal.ui.ink
import tubcal.ui.press

/** A YouTube video, on its own or in a list that goes on by itself. */
class Video(first: JsonObject, private val list: List<JsonObject> = emptyList()) : Play() {
    override val elsewhere get() = "Open it on YouTube" to "https://m.youtube.com/watch?v=${id.removePrefix("yt:")}"
    override var item by mutableStateOf(first)
        private set
    override val id = first.s("id")
    override val module = "videos"
    override val title get() = item.s("title")
    override val by get() = item.s("source")
    override val picture get() = Tube.thumb(item.vid)
    override val goesOn get() = list.size > 1
    var info by mutableStateOf<StreamInfo?>(null)
        private set

    override suspend fun stream(): Stream {
        val i = Tube.video(item.vid)
        info = i
        // now all of it is known: that's what's kept
        item = Tube.item(item.vid, i.name, i.uploaderName, Tube.channelOf(i.uploaderUrl), i.uploadDate?.instant?.epochSecond ?: item.i("published_at"), i.viewCount.takeIf { it >= 0 }, i.duration.takeIf { it > 0 })
        return Tube.stream(i)
    }

    /** The videos YouTube puts beside this one. */
    fun related() = info?.relatedItems?.mapNotNull { r -> Tube.item(r)?.takeIf { it.s("id").startsWith("yt:") } }?.distinctBy { it.s("id") }

    private fun beside(by: Int) = list.indexOfFirst { it.s("id") == id }.takeIf { it >= 0 }?.let { list.getOrNull(it + by) }?.let { Video(it, list) }
    override fun next(): Play? = if (list.isEmpty()) related()?.firstOrNull()?.let { Video(it) } else beside(1)
    override fun before(): Play? = beside(-1)

    @Composable
    override fun Below() = Under(this, list)
}

@Composable
private fun Under(v: Video, list: List<JsonObject>) {
    var tab by remember(v) { mutableIntStateOf(0) }
    val state = rememberLazyListState()
    val scope = rememberCoroutineScope()
    val said = remember(v) { lazy { Talk(scope, v.item.vid) } }
    LaunchedEffect(v) { state.scrollToItem(0) }
    if (tab == 1) More(state) { if (said.value.top.items.isNotEmpty()) said.value.top.more() }
    LazyColumn(Modifier.fillMaxSize(), state, PaddingValues(bottom = 24.dp + WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding())) {
        item("head") { About(v) }
        if (Engine.stream?.marks.orEmpty().size > 1) item("marks") { Chapters() }
        item("tabs") { Tabs(listOf(Tab("Up next"), Tab("Comments")), tab, modifier = Modifier.padding(top = 8.dp, bottom = 6.dp)) { tab = it } }
        if (tab == 0) next(v, list) else comments(v, said.value)
    }
}

@Composable
private fun About(v: Video) = Column(Modifier.fillMaxWidth().padding(horizontal = Gap.edge).padding(top = 16.dp), Arrangement.spacedBy(8.dp)) {
    val i = v.info
    var open by remember(v) { mutableStateOf(false) }
    Title(v.title, Type.name.copy(fontSize = 21.sp, lineHeight = 27.sp), lines = if (open) 8 else 3)
    val at = v.item.i("published_at") ?: 0
    Facts(v.item.i("score")?.let { Fmt.many(it, "view") }, if (at > 0) (if (i == null) Fmt.rough(at) else Fmt.ago(at)) else null, i?.likeCount?.takeIf { it > 0 }?.let { "${Fmt.count(it)} likes" })
    if (v.item.channel.isNotEmpty()) Row(Modifier.fillMaxWidth().padding(top = 4.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
        val c = v.item.channel
        val face = i?.uploaderAvatars?.let { Tube.best(it) } ?: Follows.find(c)?.s("thumbnail")
        Row(Modifier.weight(1f).press(RoundedCornerShape(Round.m)) { Nav.open("channel:$c"); Stage.down() }, Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
            Face(face, v.by, 40.dp)
            Column(Modifier.weight(1f)) {
                Text(v.by, style = Type.strong, maxLines = 1, overflow = TextOverflow.Ellipsis)
                i?.uploaderSubscriberCount?.takeIf { it > 0 }?.let { Text("${Fmt.count(it)} subscribers", color = ink.ink3, style = Type.small, maxLines = 1) }
            }
        }
        SaveButton(v.item)
        val on = Follows.has(c)
        Button(if (on) "Following" else "Follow", kind = if (on) Kind.Line else Kind.Paper, small = true, caps = false) { if (on) Follows.drop(c) else Follows.follow(c, v.by, face ?: "") }
    }
    val words = i?.description?.takeIf { it.content().isNotBlank() }
    if (words != null) {
        val shape = RoundedCornerShape(Round.m)
        val tint = ink.ink
        val text = remember(words, tint) { linked(words, tint) { to -> follow(to, v.item.vid) } }
        Column(Modifier.fillMaxWidth().padding(top = 4.dp).background(ink.panel, shape).press(shape, label = if (open) "Fold" else "Read it all") { open = !open }.padding(14.dp)) {
            Text(text, color = ink.ink2, style = Type.small, maxLines = if (open) Int.MAX_VALUE else 3, overflow = TextOverflow.Ellipsis)
        }
    }
}

/** A link in a description or a comment: a time in this video, another video, a channel, or the web. */
private fun follow(to: String, here: String) {
    val v = Tube.videoOf(to)
    val t = Regex("[?&]t=(\\d+)").find(to)?.groupValues?.get(1)?.toDoubleOrNull()
    if (v == here && t != null) {
        Engine.seek(t)
        Engine.resume()
    } else if (Fmt.host(to).removePrefix("m.") in setOf("youtube.com", "youtu.be") && Videos.go(to)) {
        if (v == null) Stage.down()
    } else Window.web(to)
}

/** YouTube writes these as HTML; only its words and links are kept. */
private fun linked(d: Description, tint: Color, go: (String) -> Unit): AnnotatedString {
    if (d.type() != Description.Type.HTML) return AnnotatedString(d.content().trim())
    val s: Spanned = HtmlCompat.fromHtml(d.content(), HtmlCompat.FROM_HTML_MODE_COMPACT)
    val text = s.toString().trimEnd()
    return buildAnnotatedString {
        append(text)
        s.getSpans(0, s.length, URLSpan::class.java).forEach { u ->
            val a = s.getSpanStart(u).coerceAtMost(text.length)
            val b = s.getSpanEnd(u).coerceAtMost(text.length)
            if (a < b) addLink(LinkAnnotation.Clickable(u.url, TextLinkStyles(SpanStyle(tint, fontWeight = FontWeight.W600))) { go(u.url) }, a, b)
        }
    }
}

@Composable
private fun Chapters() {
    val marks = Engine.stream?.marks.orEmpty()
    val at = marks.indexOfLast { it.at <= Engine.position + 0.3 }
    val state = rememberLazyListState()
    LaunchedEffect(at) { if (at >= 0) state.animateScrollToItem((at - 1).coerceAtLeast(0)) }
    LazyRow(Modifier.padding(top = 14.dp), state, PaddingValues(horizontal = Gap.edge), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        itemsIndexed(marks) { i, m ->
            val shape = RoundedCornerShape(Round.m)
            Column(
                Modifier.width(150.dp).height(64.dp).background(if (i == at) ink.panel2 else ink.panel, shape).then(if (i == at) Modifier.border(1.dp, ink.ruleStrong, shape) else Modifier)
                    .press(shape) { Engine.seek(m.at) }.padding(horizontal = 12.dp, vertical = 8.dp),
                Arrangement.SpaceBetween,
            ) {
                Text(m.title, color = if (i == at) ink.ink else ink.ink2, style = Type.small.copy(fontWeight = FontWeight.W600, lineHeight = 16.sp), maxLines = 2, overflow = TextOverflow.Ellipsis)
                Text(Fmt.clockOf(m.at), color = ink.ink3, style = Type.tiny)
            }
        }
    }
}

private fun LazyListScope.next(v: Video, list: List<JsonObject>) {
    if (Engine.queue.isNotEmpty()) {
        item("qh") { Heading("Your queue") }
        items(Engine.queue.toList(), { "q" + it.id }) { q ->
            if (q is Video) VideoRow(q.item) {
                Engine.queue.remove(q)
                Engine.play(q, show = false)
            }
        }
    }
    if (list.size > 1) {
        val at = list.indexOfFirst { it.s("id") == v.id }
        item("lh") { Heading("In this list", note = "${at + 1} of ${list.size}") }
        items(list.drop(at + 1).take(30), { "l" + it.s("id") }) { x -> VideoRow(x) { Engine.play(Video(x, list), show = false) } }
        item("lr") { Rule(Modifier.padding(horizontal = Gap.edge, vertical = 14.dp)) }
    }
    val related = v.related()
    if (related == null) item("wait") { if (Engine.trouble == null) Breathing("Looking", Modifier.padding(Gap.edge)) }
    else items(related, { "r" + it.s("id") }) { x -> VideoRow(x) { Engine.play(Video(x), show = false) } }
}

// ── what people say ─────────────────────────────────────────────────────────

private class Talk(scope: CoroutineScope, private val vid: String) {
    var count by mutableIntStateOf(0)
    var off by mutableStateOf(false)
    val top = Pages<CommentsInfoItem>(scope, { it.commentId ?: it.hashCode() }) { after ->
        val s = Tube.comments(vid, after)
        if (after == null) {
            count = s.count
            off = s.off
        }
        s.items to s.next
    }
}

private fun LazyListScope.comments(v: Video, t: Talk) {
    val top = t.top
    if (top.items.isEmpty()) item("none") {
        val bad = top.trouble
        if (bad != null) Trouble(bad, Modifier.padding(Gap.edge)) { top.more() }
        else if (top.busy) Breathing("Reading the comments", Modifier.padding(Gap.edge))
        else Text(if (t.off) "Comments are switched off." else "No comments yet.", Modifier.padding(Gap.edge), ink.ink3, style = Type.body)
        return@item
    }
    if (t.count > 0) item("count") { Text(Fmt.many(t.count, "comment"), Modifier.padding(horizontal = Gap.edge, vertical = 10.dp), ink.ink3, style = Type.small) }
    items(top.items, { "c" + (it.commentId ?: it.hashCode()) }) { c -> Comment(c, v) }
    if (top.busy) item("busy") { Breathing(modifier = Modifier.padding(Gap.edge)) }
}

@Composable
private fun Comment(c: CommentsInfoItem, v: Video, inner: Boolean = false) {
    var open by remember(c) { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    var replies by remember(c) { mutableStateOf<Pages<CommentsInfoItem>?>(null) }
    val tint = ink.ink
    val text = remember(c, tint) { linked(c.commentText, tint) { follow(it, v.item.vid) } }
    Row(Modifier.fillMaxWidth().padding(horizontal = if (inner) 0.dp else Gap.edge, vertical = 9.dp), Arrangement.spacedBy(12.dp)) {
        Face(Tube.best(c.uploaderAvatars, 80), c.uploaderName ?: "", if (inner) 26.dp else 32.dp)
        Column(Modifier.weight(1f), Arrangement.spacedBy(3.dp)) {
            Row(horizontalArrangement = Arrangement.spacedBy(7.dp), verticalAlignment = Alignment.CenterVertically) {
                Text((c.uploaderName ?: "").removePrefix("@"), Modifier.weight(1f, false), ink.ink2, style = Type.small.copy(fontWeight = FontWeight.W600), maxLines = 1, overflow = TextOverflow.Ellipsis)
                if (c.isChannelOwner) Pill("Author", tint = ink.ink2, fill = ink.panel2)
                if (c.isPinned) Glyph(R.drawable.ic_pin, 12.dp, ink.ink3, label = "Pinned")
                Text(c.textualUploadDate ?: "", color = ink.ink3, style = Type.tiny, maxLines = 1)
            }
            Text(text, Modifier.press(role = null) { open = !open }, style = Type.body.copy(fontSize = 14.5.sp, lineHeight = 20.5.sp), maxLines = if (open) Int.MAX_VALUE else 6, overflow = TextOverflow.Ellipsis)
            Row(Modifier.padding(top = 3.dp), Arrangement.spacedBy(14.dp), Alignment.CenterVertically) {
                if (c.likeCount > 0) Row(horizontalArrangement = Arrangement.spacedBy(5.dp), verticalAlignment = Alignment.CenterVertically) {
                    Glyph(R.drawable.ic_thumbs_up, 13.dp, ink.ink3)
                    Text(Fmt.count(c.likeCount.toLong()), color = ink.ink3, style = Type.tiny)
                }
                if (c.isHeartedByUploader) Glyph(R.drawable.ic_heart_fill, 12.dp, ink.shu, label = "The author liked this")
                if (c.replies != null && !inner) Text(
                    if (replies != null) "Fold" else if (c.replyCount > 0) Fmt.many(c.replyCount, "reply", "replies") else "Replies",
                    Modifier.press(RoundedCornerShape(Round.s)) {
                        replies = if (replies != null) null else Pages(scope, { it.commentId ?: it.hashCode() }) { after -> Tube.comments(v.item.vid, after ?: c.replies).let { it.items to it.next } }
                    }.padding(horizontal = 4.dp, vertical = 3.dp), ink.ink2, style = Type.tiny.copy(fontWeight = FontWeight.W600),
                )
            }
            replies?.let { r ->
                r.items.forEach { Comment(it, v, inner = true) }
                if (r.busy) Breathing(modifier = Modifier.padding(vertical = 8.dp))
                else if (!r.ended) Button("More replies", kind = Kind.Quiet, small = true) { r.more() }
            }
        }
    }
}

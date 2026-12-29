package tubcal.videos

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.serialization.json.JsonObject
import tubcal.R
import tubcal.core.Fmt
import tubcal.core.Nav
import tubcal.core.Places
import tubcal.core.Saved
import tubcal.core.Say
import tubcal.core.b
import tubcal.core.i
import tubcal.core.obj
import tubcal.core.s
import tubcal.player.Engine
import tubcal.ui.Button
import tubcal.ui.Face
import tubcal.ui.Facts
import tubcal.ui.Gap
import tubcal.ui.Glyph
import tubcal.ui.Kind
import tubcal.ui.Line
import tubcal.ui.Picture
import tubcal.ui.Progress
import tubcal.ui.Round
import tubcal.ui.Sheet
import tubcal.ui.SheetTitle
import tubcal.ui.Title
import tubcal.ui.Type
import tubcal.ui.Window
import tubcal.ui.dim
import tubcal.ui.ink
import tubcal.ui.press

/** Its picture, with how long it is and how far you got. */
@Composable
fun Still(i: JsonObject, modifier: Modifier, large: Boolean = false) = Picture(if (large) Tube.large(i.vid) else i.s("thumbnail"), modifier) {
    val part = Places.part(i.s("id"))
    val long = i.obj("extra").i("length_seconds") ?: 0
    val note = if (i.live == "is_live") "Live" else if (i.live == "is_upcoming") "Soon" else if (long > 0) Fmt.clockOf(long.toDouble()) else if (i.obj("extra").b("short")) "Short" else ""
    if (note.isNotEmpty()) Text(
        note, Modifier.align(Alignment.BottomEnd).padding(6.dp).background(if (note == "Live") Color(0xFFAD563D) else Color(0xBF000000), RoundedCornerShape(5.dp)).padding(horizontal = 6.dp, vertical = 2.dp),
        Color.White, style = Type.tiny.copy(fontWeight = FontWeight.W600),
    )
    if (part != null && part > 0.01f) Progress(part, Modifier.align(Alignment.BottomCenter))
}

private fun facts(i: JsonObject): Array<String?> {
    val at = i.i("published_at") ?: 0
    return arrayOf(
        if (i.live == "is_upcoming" && at > 0) Fmt.until(at) else if (at > 0) Fmt.rough(at) else null,
        i.i("score")?.takeIf { it > 0 }?.let { "${Fmt.count(it)} ${if (i.live == "is_live") "watching" else "views"}" },
    )
}

@Composable
fun VideoRow(i: JsonObject, by: Boolean = true, open: () -> Unit = { Videos.play(i) }) = Held(i) { more ->
    val seen = Places[i.s("id")]?.done == true
    Row(Modifier.fillMaxWidth().press(long = more, does = open).dim(seen, 0.6f).padding(horizontal = Gap.edge, vertical = 8.dp), Arrangement.spacedBy(14.dp)) {
        Still(i, Modifier.width(148.dp).aspectRatio(16f / 9f))
        Column(Modifier.weight(1f), Arrangement.spacedBy(3.dp)) {
            Title(i.s("title"), Type.title.copy(fontSize = 15.5.sp, lineHeight = 20.sp), lines = 3)
            if (by) Text(i.s("source"), color = ink.ink2, style = Type.small, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Facts(*facts(i))
        }
    }
}

/** The full width: for the newest, and for a stream that's on. */
@Composable
fun VideoCard(i: JsonObject, modifier: Modifier = Modifier) = Held(i) { more ->
    Column(modifier.press(RoundedCornerShape(Round.m), long = more) { Videos.play(i) }, Arrangement.spacedBy(8.dp)) {
        Still(i, Modifier.fillMaxWidth().aspectRatio(16f / 9f), large = true)
        Title(i.s("title"), Type.name.copy(fontSize = 20.sp, lineHeight = 26.sp), lines = 3)
        Row(horizontalArrangement = Arrangement.spacedBy(9.dp), verticalAlignment = Alignment.CenterVertically) {
            Follows.find(i.channel)?.let { Face(it.s("thumbnail"), it.s("title"), 22.dp) }
            Facts(i.s("source"), *facts(i), modifier = Modifier.weight(1f))
        }
    }
}

@Composable
fun SmallCard(i: JsonObject) = Held(i) { more ->
    Column(Modifier.width(214.dp).press(RoundedCornerShape(Round.m), long = more) { Videos.play(i) }, Arrangement.spacedBy(6.dp)) {
        Still(i, Modifier.fillMaxWidth().aspectRatio(16f / 9f))
        Title(i.s("title"), Type.title.copy(fontSize = 15.sp, lineHeight = 19.5.sp), lines = 2)
        Facts(i.s("source"), facts(i)[0])
    }
}

/** What else there is to do with it, when it's held. */
@Composable
private fun Held(i: JsonObject, content: @Composable (() -> Unit) -> Unit) {
    var open by remember { mutableStateOf(false) }
    content { open = true }
    if (open) Sheet({ open = false }) { close ->
        SheetTitle(i.s("title"), i.s("source"))
        val id = i.s("id")
        if (Engine.now != null) {
            Line("Play it next", R.drawable.ic_list_plus) { close { Engine.queue.add(0, Video(i)); Say.it("It's next") } }
            Line("Put it in the queue", R.drawable.ic_list_video) { close { Engine.queue.add(Video(i)); Say.it("In the queue") } }
        }
        Line(if (Saved.has(id)) "Take it off Saved" else "Save", if (Saved.has(id)) R.drawable.ic_bookmark_fill else R.drawable.ic_bookmark) { close { Saved.toggle(i) } }
        if (i.channel.isNotEmpty()) Line("The channel", R.drawable.ic_user, i.s("source")) { close { Nav.open("channel:${i.channel}") } }
        Line("Share", R.drawable.ic_share) { close { Window.share(i.s("url"), i.s("title")) } }
        val p = Places[id]
        if (p?.done != true) Line("Mark as watched", R.drawable.ic_check) {
            close {
                val d = (i.obj("extra").i("length_seconds") ?: 1).toDouble()
                Places.at("videos", i, d, d)
            }
        }
        if (p != null) Line("Take it out of your history", R.drawable.ic_history) { close { Places.drop(id) } }
    }
}

@Composable
fun ListRow(x: JsonObject) = Row(Modifier.fillMaxWidth().press { Nav.open("playlist:${x.s("id")}") }.padding(horizontal = Gap.edge, vertical = 8.dp), Arrangement.spacedBy(14.dp)) {
    Picture(x.s("thumbnail"), Modifier.width(148.dp).aspectRatio(16f / 9f)) {
        Row(Modifier.align(Alignment.BottomEnd).padding(6.dp).background(Color(0xBF000000), RoundedCornerShape(5.dp)).padding(horizontal = 6.dp, vertical = 2.dp), Arrangement.spacedBy(5.dp), Alignment.CenterVertically) {
            Glyph(R.drawable.ic_list_video, 12.dp, Color.White)
            x.i("count")?.let { Text("$it", color = Color.White, style = Type.tiny.copy(fontWeight = FontWeight.W600)) }
        }
    }
    Column(Modifier.weight(1f), Arrangement.spacedBy(3.dp)) {
        Title(x.s("title"), Type.title.copy(fontSize = 15.5.sp, lineHeight = 20.sp), lines = 3)
        Facts("Playlist", x.s("by").ifEmpty { null })
    }
}

@Composable
fun FoundChannel(x: JsonObject) = Row(Modifier.fillMaxWidth().press { Nav.open("channel:${x.s("id")}") }.padding(horizontal = Gap.edge, vertical = 12.dp), Arrangement.spacedBy(16.dp), Alignment.CenterVertically) {
    Face(x.s("thumbnail"), x.s("title"), 58.dp)
    Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
        Text(x.s("title"), style = Type.strong, maxLines = 1, overflow = TextOverflow.Ellipsis)
        Facts(x.i("subscribers")?.let { "${Fmt.count(it)} subscribers" })
        if (x.s("about").isNotEmpty()) Text(x.s("about"), color = ink.ink3, style = Type.small, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
    val on = Follows.has(x.s("id"))
    Button(if (on) "Following" else "Follow", kind = Kind.Line, small = true, on = !on) { Follows.follow(x.s("id"), x.s("title"), x.s("thumbnail")) }
}

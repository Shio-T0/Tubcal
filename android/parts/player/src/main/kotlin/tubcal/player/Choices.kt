package tubcal.player

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import tubcal.R
import tubcal.core.Fmt
import tubcal.core.Saved
import tubcal.core.s
import tubcal.ui.Choose
import tubcal.ui.Glyph
import tubcal.ui.Line
import tubcal.ui.Sheet
import tubcal.ui.SheetTitle
import tubcal.ui.Slide
import tubcal.ui.Window
import tubcal.ui.ink

/** When it stops by itself, for a room that draws its own page. */
@Composable
fun Stops(away: () -> Unit) = Engine.now?.let { PlayerSheet(it, "sleep", away) } ?: Unit

/** How it plays: each choice opens in the same sheet. */
@Composable
internal fun PlayerSheet(p: Play, first: String, away: () -> Unit) = Sheet(away) { close ->
    var page by remember { mutableStateOf(first) }
    @Composable
    fun go(name: String, icon: Int, now: String, to: String) = Line(name, icon, end = {
        androidx.compose.material3.Text(now, color = ink.ink2, style = tubcal.ui.Type.small)
        Glyph(R.drawable.ic_chevron_right, 16.dp, ink.ink3)
    }) { page = to }
    when (page) {
        "all" -> {
            SheetTitle(p.title, p.by)
            val s = Engine.stream
            if (s?.live != true) go("Speed", R.drawable.ic_gauge, speeds.find { it.first == Set.speed }?.second ?: "", "speed")
            if (!p.sound && Engine.heights.isNotEmpty()) go("Picture", R.drawable.ic_sliders_horizontal, (if (Engine.asked == 0) "By itself" else "") + (if (Engine.height > 0) (if (Engine.asked == 0) ", " else "") + "${Engine.height}p" else ""), "height")
            if (s?.words?.isNotEmpty() == true) go("Subtitles", R.drawable.ic_captions, Engine.wordsOn?.label ?: "Off", "words")
            if (p.voices.size > 1) go("Voices", R.drawable.ic_users, p.voices.find { it.first == p.voice }?.second ?: "", "voice")
            go("Stop after a while", R.drawable.ic_moon, if (Sleep.after) "When it ends" else if (Sleep.at > 0) "At ${Fmt.clock(Sleep.at / 1000)}" else "Off", "sleep")
            val id = p.item.s("id")
            Line(if (Saved.has(id)) "Take it off Saved" else "Save", if (Saved.has(id)) R.drawable.ic_bookmark_fill else R.drawable.ic_bookmark) { close { Saved.toggle(p.item) } }
            val url = p.item.s("url")
            if (url.isNotEmpty()) Line("Share", R.drawable.ic_share) { close { Window.share(url, p.title) } }
        }
        "speed" -> {
            SheetTitle("Speed")
            speeds.forEach { (v, name) -> Line(name, chosen = v == Set.speed) { close { Engine.speed(v) } } }
        }
        "height" -> {
            SheetTitle("Picture", note = "Only for this one. What it starts with is in Settings.")
            Line("By itself", note = "As fine as the connection carries", chosen = Engine.asked == 0) { close { Engine.pick(0) } }
            Engine.heights.forEach { h -> Line("${h}p", chosen = Engine.asked == h) { close { Engine.pick(h) } } }
        }
        "words" -> {
            SheetTitle("Subtitles")
            Line("Off", chosen = Engine.wordsOn == null) { close { Engine.words(null) } }
            Engine.stream?.words?.forEach { w -> Line(w.label, chosen = Engine.wordsOn?.url == w.url) { close { Engine.words(w) } } }
            Column(Modifier.padding(horizontal = 2.dp)) {
                Slide("Size", Set.wordsSize, 0.7f..1.8f, 0.1f, { "${Math.round(it * 100)}%" }) { Set.wordsSize = it }
                Choose("Behind the words", "", backs, Set.wordsBack) { Set.wordsBack = it }
            }
        }
        "voice" -> {
            SheetTitle("Voices")
            p.voices.forEach { (k, name) -> Line(name, chosen = k == p.voice) { close { if (k != p.voice) p.with(k)?.let { Engine.play(it, Engine.position, show = false) } } } }
        }
        "sleep" -> {
            SheetTitle("Stop after a while", note = "The sound sinks over the last seconds.")
            Line("Off", chosen = !Sleep.on) { close { Sleep.off() } }
            Line("When it ends", chosen = Sleep.after) { close { Sleep.end() } }
            listOf(10, 20, 30, 45, 60, 90).forEach { n -> Line("In $n minutes") { close { Sleep.minutes(n) } } }
        }
    }
}

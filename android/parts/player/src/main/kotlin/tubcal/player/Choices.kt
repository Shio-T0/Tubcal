package tubcal.player

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import tubcal.R
import tubcal.core.Fmt
import tubcal.core.Saved
import tubcal.core.s
import tubcal.ui.Button
import tubcal.ui.Choose
import tubcal.ui.Gap
import tubcal.ui.Glyph
import tubcal.ui.Kind
import tubcal.ui.Line
import tubcal.ui.Sheet
import tubcal.ui.SheetTitle
import tubcal.ui.Slide
import tubcal.ui.Type
import tubcal.ui.Window
import tubcal.ui.ink
import tubcal.ui.press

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
            if (!p.sound && Engine.heights.isNotEmpty()) go("Quality", R.drawable.ic_sliders_horizontal, (if (Engine.asked == 0) "Auto" else "") + (if (Engine.height > 0) (if (Engine.asked == 0) ", " else "") + "${Engine.height}p" else ""), "height")
            if (Engine.words.isNotEmpty()) go("Subtitles", R.drawable.ic_captions, Engine.wordsOn?.label ?: "Off", "words")
            if (p.voices.size > 1) go("Audio", R.drawable.ic_users, p.voices.find { it.first == p.voice }?.second ?: "", "voice")
            if (!p.sound && !Light.allowed) go("Phone brightness", R.drawable.ic_sun, "Not allowed", "light")
            go("Sleep timer", R.drawable.ic_moon, if (Sleep.after) "When it ends" else if (Sleep.at > 0) "At ${Fmt.clock(Sleep.at / 1000)}" else "Off", "sleep")
            val id = p.item.s("id")
            Line(if (Saved.has(id)) "Remove from Saved" else "Save", if (Saved.has(id)) R.drawable.ic_bookmark_fill else R.drawable.ic_bookmark) { close { Saved.toggle(p.item) } }
            val url = p.item.s("url")
            if (url.isNotEmpty()) Line("Share", R.drawable.ic_share) { close { Window.share(url, p.title) } }
        }
        "speed" -> {
            SheetTitle("Speed")
            speeds.forEach { (v, name) -> Line(name, chosen = v == Set.speed) { close { Engine.speed(v) } } }
        }
        "height" -> {
            SheetTitle("Quality", note = "Only for this video. The default is in Settings.")
            Line("Auto", note = "Adjusts to your connection", chosen = Engine.asked == 0) { close { Engine.pick(0) } }
            Engine.heights.forEach { h -> Line("${h}p", chosen = Engine.asked == h) { close { Engine.pick(h) } } }
        }
        "words" -> {
            SheetTitle("Subtitles")
            WordsList { close { Engine.words(it) } }
            Column(Modifier.padding(horizontal = 2.dp)) {
                Slide("Size", Set.wordsSize, 0.7f..1.8f, 0.1f, { "${Math.round(it * 100)}%" }) { Set.wordsSize = it }
                Choose("Subtitle background", "", backs, Set.wordsBack) { Set.wordsBack = it }
            }
        }
        "voice" -> {
            SheetTitle("Audio")
            p.voices.forEach { (k, name) -> Line(name, chosen = k == p.voice) { close { if (k != p.voice) p.with(k)?.let { Engine.play(it, Engine.position, show = false) } } } }
        }
        "light" -> {
            SheetTitle("Change the phone's brightness?", note = "In full screen, a swipe up or down on the left can move the phone's own brightness. Android needs your permission for that. Without it, the change only lasts until you leave full screen.")
            Button("Open settings", Modifier.fillMaxWidth().padding(horizontal = Gap.edge, vertical = 8.dp)) { close { Window.start(Light.allow()) } }
        }
        "sleep" -> {
            SheetTitle("Sleep timer", note = "The sound fades out at the end.")
            Line("Off", chosen = !Sleep.on) { close { Sleep.off() } }
            Line("When it ends", chosen = Sleep.after) { close { Sleep.end() } }
            listOf(10, 20, 30, 45, 60, 90).forEach { n -> Line("In $n minutes") { close { Sleep.minutes(n) } } }
        }
    }
}

/** How many of one place's are shown before "Show more". */
const val FEW = 8

/** The subtitles there are. From several places, they're listed by place, one open at a time. */
@Composable
fun WordsList(pick: (Words?) -> Unit) {
    val on = Engine.wordsOn
    val from = Engine.words.groupBy { it.from.ifEmpty { "With the video" } }
    var open by rememberSaveable(Engine.now?.id) { mutableStateOf<String?>(null) }
    val shown = open ?: from.entries.find { (_, l) -> l.any { it.url == on?.url } }?.key ?: from.keys.firstOrNull()
    Line("Off", chosen = on == null) { pick(null) }
    from.forEach { (name, all) ->
        val one = from.size == 1 && all[0].from.isEmpty()
        if (!one) Place(name, all.size, name == shown) { open = if (name == shown) "" else name }
        if (one || name == shown) Few(all, name, { it.url == on?.url }) { w -> Line(w.label, chosen = w.url == on?.url) { pick(w) } }
    }
}

/** Where some of them come from. */
@Composable
fun Place(name: String, count: Int, open: Boolean, does: () -> Unit) = Row(
    Modifier.fillMaxWidth().heightIn(min = 50.dp).press(label = if (open) "Close" else "Open", does = does).padding(horizontal = Gap.edge, vertical = 10.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically,
) {
    Text(name, Modifier.weight(1f), if (open) ink.ink else ink.ink2, style = Type.strong)
    Text("$count", color = ink.ink3, style = Type.small)
    Glyph(if (open) R.drawable.ic_chevron_up else R.drawable.ic_chevron_down, 16.dp, ink.ink3)
}

/** The first few of a long list, and the rest when they're asked for. */
@Composable
fun <T> Few(all: List<T>, key: Any?, on: (T) -> Boolean, line: @Composable (T) -> Unit) {
    var whole by rememberSaveable(key) { mutableStateOf(all.indexOfFirst(on) >= FEW) }
    (if (whole) all else all.take(FEW)).forEach { line(it) }
    if (!whole && all.size > FEW) Button("Show ${all.size - FEW} more", Modifier.padding(horizontal = 6.dp), kind = Kind.Quiet, small = true) { whole = true }
}

package tubcal.read

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.unit.dp
import tubcal.R
import tubcal.anilist.Account
import tubcal.anilist.AniList
import tubcal.core.Nav
import tubcal.ui.*

@Composable
internal fun ReadSettings() {
    LaunchedEffect(Unit) { Sources.look() }
    Account()
    if (AniList.connected) Group {
        Switch("Update progress on AniList", value = Set.sync, about = "Finishing a chapter updates your progress, never backwards.") { Set.sync = it }
    }
    Group {
        val n = Sources.count
        Setting("Sources", if (n == null) "" else if (n == 0) "None yet" else "$n on", does = { Nav.open("read-sources") }) { Glyph(R.drawable.ic_chevron_right, 17.dp, ink.ink3) }
    }
    Group("Pages") {
        Choose("Page direction", "", listOf("rtl" to "Right to left", "ltr" to "Left to right", "down" to "Vertical scroll"), Set.turn, "Manga is read from right to left. Webtoons always scroll down.") { Set.turn = it }
        Choose("Two pages side by side", options = listOf("auto" to "In landscape", "double" to "Always", "single" to "Never"), on = Set.layout) { Set.layout = it }
    }
    Group("Text files") {
        Choose("Text size", options = listOf(0 to "Small", 1 to "Normal", 2 to "Large", 3 to "Larger"), on = Set.size) { Set.size = it }
        Choose("Font", options = listOf(true to "Serif", false to "Sans"), on = Set.serif) { Set.serif = it }
        Choose("Margins", options = listOf(0 to "Narrow", 1 to "Normal", 2 to "Wide"), on = Set.margin) { Set.margin = it }
    }
    Group("Reader") {
        Choose("Theme", options = listOf("auto" to "Same as Tubcal", "paper" to "Light", "sepia" to "Sepia", "night" to "Dark"), on = Set.tone) { Set.tone = it }
        Switch("Volume keys turn pages", value = Set.keys) { Set.keys = it }
        Switch("Keep the screen on", value = Set.awake) { Set.awake = it }
    }
    Group("New chapters") {
        Choose("Check for new chapters", "", listOf(60 to "Every hour", 180 to "Every 3 hours", 360 to "Every 6 hours", 1440 to "Once a day", 0 to "Manually"), Set.every) { Set.every = it }
        Switch("Notify me about new chapters", "", Set.notices, Set.every > 0) { on -> if (on) Window.notices { Set.notices = true } else Set.notices = false }
    }
    Group {
        Switch("Adult titles", value = Set.adult, about = "Shows titles and sources that are marked as adult.") { Set.adult = it }
    }
}

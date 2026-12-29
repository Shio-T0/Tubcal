package tubcal.read

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import tubcal.anilist.Account
import tubcal.anilist.AniList
import tubcal.ui.*

@Composable
internal fun ReadSettings() {
    var sites by remember { mutableStateOf<List<Site>>(emptyList()) }
    LaunchedEffect(Unit) { sites = Lib.ask("sources").to() }
    Account()
    if (AniList.connected) Group {
        Switch("Update progress on AniList", value = Set.sync, about = "Finishing a chapter updates your progress, never backwards.") { Set.sync = it }
    }
    Group("Manga and webtoons") {
        Choose("Page direction", "", listOf("rtl" to "Right to left", "ltr" to "Left to right", "down" to "Vertical scroll"), Set.turn, "Manga is read from right to left. Webtoons always scroll down.") { Set.turn = it }
        Choose("Two pages side by side", options = listOf("auto" to "In landscape", "double" to "Always", "single" to "Never"), on = Set.layout) { Set.layout = it }
    }
    Group("Text") {
        Choose("Text size", options = listOf(0 to "Small", 1 to "Normal", 2 to "Large", 3 to "Larger"), on = Set.size) { Set.size = it }
        Choose("Font", options = listOf(true to "Serif", false to "Sans"), on = Set.serif) { Set.serif = it }
        Choose("Margins", options = listOf(0 to "Narrow", 1 to "Normal", 2 to "Wide"), on = Set.margin) { Set.margin = it }
        Choose("Furigana", "", listOf("after" to "In brackets", "hide" to "Hidden"), Set.ruby, "Shows a kanji's reading after the word, in brackets.") { Set.ruby = it }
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
    if (sites.isNotEmpty()) Group("Sites") {
        sites.forEach { s -> Switch(s.name, s.about, s.id !in Set.off) { on -> Set.off = if (on) Set.off - s.id else Set.off + s.id } }
    }
    LinksHere("Open links to these sites in Tubcal", Read.links)
    Group {
        Switch("Adult works", value = Set.adult, about = "Shows works their sites mark as adult.") { Set.adult = it }
    }
}

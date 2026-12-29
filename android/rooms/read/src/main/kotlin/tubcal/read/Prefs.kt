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
        Switch("Count chapters on AniList", "A chapter you finish moves your list on to it, never back.", Set.sync) { Set.sync = it }
    }
    Group("Pictures") {
        Choose("Pages turn", "Manga is drawn to be read from right to left. Webtoons always go down.", listOf("rtl" to "Right to left", "ltr" to "Left to right", "down" to "Down, in one strip"), Set.turn) { Set.turn = it }
        Choose("Two pages side by side", options = listOf("auto" to "When the phone is held wide", "double" to "Always", "single" to "Never"), on = Set.layout) { Set.layout = it }
    }
    Group("Words") {
        Choose("Size", options = listOf(0 to "Small", 1 to "Usual", 2 to "Large", 3 to "Larger"), on = Set.size) { Set.size = it }
        Choose("Letters", options = listOf(true to "Serif", false to "Sans"), on = Set.serif) { Set.serif = it }
        Choose("Margins", options = listOf(0 to "Narrow", 1 to "Usual", 2 to "Wide"), on = Set.margin) { Set.margin = it }
        Choose("Readings of Japanese words", "The small letters over a word that say how it's read.", listOf("after" to "In brackets", "hide" to "Left out"), Set.ruby) { Set.ruby = it }
    }
    Group("While you read") {
        Choose("Paper", options = listOf("auto" to "As the rest of Tubcal", "paper" to "Paper", "sepia" to "Sepia", "night" to "Night"), on = Set.tone) { Set.tone = it }
        Switch("Volume keys turn pages", value = Set.keys) { Set.keys = it }
        Switch("Keep the screen on", value = Set.awake) { Set.awake = it }
    }
    Group("New chapters") {
        Choose("Look for them", "In the books on your desk.", listOf(60 to "Every hour", 180 to "Every 3 hours", 360 to "Every 6 hours", 1440 to "Once a day", 0 to "Only when I ask"), Set.every) { Set.every = it }
        Switch("Tell me", "A notice when one is out.", Set.notices, Set.every > 0) { on -> if (on) Window.notices { Set.notices = true } else Set.notices = false }
    }
    if (sites.isNotEmpty()) Group("Sites") {
        sites.forEach { s -> Switch(s.name, s.about, s.id !in Set.off) { on -> Set.off = if (on) Set.off - s.id else Set.off + s.id } }
    }
    LinksHere("Open these sites' links here", Read.links)
    Group {
        Switch("Show works for adults", "Works their sites mark as such, in lists, searches and on your desk.", Set.adult) { Set.adult = it }
    }
}

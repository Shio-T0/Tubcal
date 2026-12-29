package tubcal.anime

import androidx.compose.runtime.Composable
import tubcal.anilist.Account
import tubcal.anilist.AniList
import tubcal.R
import tubcal.core.*
import tubcal.ui.*

@Composable
internal fun AnimeSettings() {
    Account()
    Group("Episodes") {
        Choose("Audio", "", listOf("sub" to "Subtitled", "dub" to "Dubbed"), Set.audio, "Used when a source has both. You can change it for a single show in the player.") { Set.audio = it }
        Switch("Hide episode spoilers", value = Set.veil, about = "Hides the titles and pictures of episodes you haven't reached.") { Set.veil = it }
        if (AniList.connected) Switch("Update AniList", value = Set.sync, about = "Episodes are marked watched on AniList at 80%.") { Set.sync = it }
    }
    if (AniList.connected) Group("Notifications") {
        Switch("New episodes", "For shows you're watching", Set.notices) { on -> if (on) Window.notices { Set.notices = true } else Set.notices = false }
    }
    LinksHere("Open AniList links in Tubcal", Anime.links)
}

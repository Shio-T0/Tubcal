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
        Choose("Start with", "When a source has both. A show you choose otherwise for stays that way.", listOf("sub" to "Subtitled", "dub" to "Dubbed"), Set.audio) { Set.audio = it }
        Switch("Cover what's ahead", "Titles and pictures of episodes past the one you're on.", Set.veil) { Set.veil = it }
        if (AniList.connected) Switch("Count on AniList", "Four fifths into an episode, your list moves on to it.", Set.sync) { Set.sync = it }
    }
    if (AniList.connected) Group("Notices") {
        Switch("New episodes", "When one airs of something you're watching.", Set.notices) { on -> if (on) Window.notices { Set.notices = true } else Set.notices = false }
    }
    LinksHere("Open AniList's links here", Anime.links)
}

// Every module there is, whether or not it's on this phone: what it's called, what
// it does, what it needs and what it keeps. The same modules as the desktop's
// (desktop/core/src/catalogue.rs), and one more, for the link with the computer.
package tubcal.core

import tubcal.R

class Choice(
    val id: String,
    val name: String,
    /** What it does, in a sentence. */
    val words: String,
    val icon: Int,
    /** Another module that comes with it. */
    val needs: List<String> = emptyList(),
    /** Splits rooms share: on the phone while a room here uses them. */
    val parts: List<String> = emptyList(),
    /** What it keeps, in words, for when it's taken off. */
    val keeps: String = "",
    /** It has a page of its own. */
    val room: Boolean = true,
    /** Its name on the bar at the bottom, where there's little room. */
    val short: String = name,
)

object Catalogue {
    val all = listOf(
        Choice(
            "videos", "Videos", "YouTube channels you follow, search and live streams.", R.drawable.ic_monitor_play,
            parts = listOf("player"), keeps = "The channels you follow and what you've watched.",
        ),
        Choice(
            "anime", "Anime", "The airing schedule, your AniList and episodes to watch.", R.drawable.ic_tv,
            parts = listOf("player", "anilist"), keeps = "Your place in episodes and this module's settings. Your list stays on AniList.",
        ),
        Choice(
            "films", "Films & Series", "Films and series from Stremio add-ons, free films and your own files.", R.drawable.ic_film,
            parts = listOf("player"), keeps = "Your lists, ratings, places and add-ons. Files in your folders are never touched.", short = "Films",
        ),
        Choice(
            "p2p", "P2P streams", "Plays films and series from other people's computers (BitTorrent). They can see your IP address while one plays.",
            R.drawable.ic_layers, needs = listOf("films"), room = false,
        ),
        Choice(
            "read", "Read", "Manga and webtoons, found on AniList and read from sources you add or your own files.", R.drawable.ic_book_open,
            parts = listOf("anilist"), keeps = "The titles on your desk, your place in each, your sources, and downloads.",
        ),
        Choice(
            "podcasts", "Podcasts", "Shows you follow, bookmarks inside episodes and offline downloads.", R.drawable.ic_waves,
            parts = listOf("player"), keeps = "Your shows, your places, the moments you marked, and downloaded episodes.",
        ),
        Choice("news", "News", "RSS, Atom and JSON feeds with a reader.", R.drawable.ic_newspaper, keeps = "Your feeds and what you've read."),
        Choice(
            "mail", "Mail", "Gmail, Outlook, or any IMAP account.", R.drawable.ic_mail,
            keeps = "Your accounts, their passwords, drafts, and the copies of your mail on this phone. Your mail stays on its server.",
        ),
        Choice(
            "calendar", "Calendar", "Google, iCloud, Outlook, Notion and any CalDAV calendar in one place, with tasks and reminders.", R.drawable.ic_calendar_days,
            keeps = "Your calendars on this phone only, your accounts and their passwords, and the copies of the others. Those stay on their servers.",
        ),
        Choice(
            "chat", "Chat", "Encrypted conversations over Matrix, on any server.", R.drawable.ic_message_square,
            keeps = "Your sign-ins, the keys to your encrypted messages, and the copies of your conversations on this phone. Without a recovery key, old encrypted messages can't be read again.",
        ),
        Choice(
            "games", "Minigames", "Chess with friends or against the phone, and puzzles.", R.drawable.ic_origami,
            keeps = "Your games, the puzzles you've solved, and your Lichess sign-in. Games on Lichess stay there.",
        ),
        Choice(
            "assistant", "Assistant", "Write or talk to the local AI on your computer.", R.drawable.ic_enso,
            needs = listOf("computer"), keeps = "Nothing on this phone. Your conversations are kept on the computer.",
        ),
        Choice(
            "computer", "Computer", "Links this phone to Tubcal on your computer and syncs the two.", R.drawable.ic_laptop,
            room = false, keeps = "The link to your computer. Anything already synced stays on this phone.",
        ),
    )

    /** Shared parts, before the rooms: a room may use them as it starts. */
    val shared = listOf("anilist", "player")

    fun of(id: String): Choice? = all.find { it.id == id }

    /** What these choices are made of: what they need, the parts they share, each once. */
    fun parts(chosen: Collection<String>): List<String> {
        val rooms = LinkedHashSet<String>()
        fun add(id: String) {
            val c = of(id) ?: return
            c.needs.forEach(::add)
            rooms += id
        }
        chosen.forEach(::add)
        val parts = rooms.flatMapTo(LinkedHashSet()) { of(it)!!.parts }
        return shared.filter { it in parts } + all.map { it.id }.filter { it in rooms }
    }

    /** What has to go with this one: the modules that need it. */
    fun leaning(id: String): List<String> = all.filter { id in it.needs }.map { it.id }
}

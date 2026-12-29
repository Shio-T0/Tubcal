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
)

object Catalogue {
    val all = listOf(
        Choice(
            "videos", "Videos", "The YouTube channels you follow, search, live streams, and a player.", R.drawable.ic_monitor_play,
            parts = listOf("player"), keeps = "The channels you follow and what you've watched.",
        ),
        Choice(
            "anime", "Anime", "What's airing, your AniList, and episodes that play here.", R.drawable.ic_tv,
            parts = listOf("player", "anilist"), keeps = "Your place in episodes, and how the room is set. Your list stays on AniList.",
        ),
        Choice(
            "films", "Films", "A film catalogue, your watchlist and diary, and films that are free to watch.", R.drawable.ic_film,
            parts = listOf("player"), keeps = "Your watchlist, diary, ratings and places.",
        ),
        Choice(
            "p2p", "P2P film streams", "Plays films from other people's computers (BitTorrent). They can see your IP address while a film plays.",
            R.drawable.ic_layers, needs = listOf("films"), room = false,
        ),
        Choice(
            "read", "Read", "Manga, webtoons and web novels from their publishers' own sites.", R.drawable.ic_book_open,
            parts = listOf("anilist"), keeps = "The books on your desk and your place in each.",
        ),
        Choice(
            "podcasts", "Podcasts", "The shows you follow, with moments you can mark and episodes kept for offline.", R.drawable.ic_waves,
            parts = listOf("player"), keeps = "Your shows, your places, the moments you marked, and downloaded episodes.",
        ),
        Choice("news", "News", "Any site's feed, laid out as a morning paper, with a reader.", R.drawable.ic_newspaper, keeps = "Your feeds and what you've read."),
        Choice(
            "mail", "Mail", "Gmail, Outlook, or any IMAP account.", R.drawable.ic_mail,
            keeps = "Your accounts, their passwords, drafts, and the copies of your mail on this phone. Your mail stays on its server.",
        ),
        Choice(
            "chat", "Chat", "Encrypted conversations over Matrix, with people on any server.", R.drawable.ic_message_square,
            keeps = "Your sign-ins, the keys to your encrypted messages, and the copies of your conversations on this phone. Without a recovery key, old encrypted messages can't be read again.",
        ),
        Choice(
            "games", "Minigames", "Small games in a raked garden. Chess, for now: with friends, against the phone, and puzzles.", R.drawable.ic_origami,
            keeps = "Your games, the puzzles you've solved, and your Lichess sign-in. Games on Lichess stay there.",
        ),
        Choice(
            "assistant", "Assistant", "Asks the local AI in Tubcal on your computer, by writing or aloud.", R.drawable.ic_enso,
            needs = listOf("computer"), keeps = "Nothing on this phone: the conversations are on the computer.",
        ),
        Choice(
            "computer", "Computer", "Links this phone with Tubcal on your computer and keeps your things in step.", R.drawable.ic_laptop,
            room = false, keeps = "The pairing. What came from the computer stays with each room.",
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

// What the Assistant on the computer has done here: it says what, this phone does it
// and tells how that went. The words go to the model, so they're whole and exact.
package tubcal.assistant

import kotlinx.serialization.json.JsonObject
import tubcal.core.*

internal object Hands {
    /** What became of it. Empty: it's on the screen. Throws `Trouble` when it couldn't be done. */
    suspend fun does(a: JsonObject): String = when (a.s("act")) {
        "open" -> open(a)
        "page" -> page(a.s("room"), a.s("page"), a.s("words"))
        "player" -> player(a.s("do"), a.f("to"))
        "save" -> save(a.obj("item"))
        "write" -> write(a)
        else -> throw Trouble("Tubcal on the phone can't do that yet.")
    }

    private fun room(id: String): Module = Modules.find(id) ?: throw Trouble("${Catalogue.of(id)?.name ?: "That room"} isn't on this phone, so nothing was opened.")

    /** A full-screen player would be over what's opened. */
    private suspend fun clear() {
        for (m in Modules.all) if (main { m.covers }) m.control("minimize", null)
    }

    private suspend fun open(a: JsonObject): String {
        val item = a.obj("item")
        if (a.b("play")) for (m in Modules.all) m.play(item, a.i("episode")?.toInt())?.let { return it }
        room(a.s("room"))
        clear()
        main {
            val route = item.s("route")
            val url = item.s("url")
            when {
                route.isNotEmpty() && Modules.ofPage(route.substringBefore(':')) != null -> Nav.open(route)
                Modules.openSaved(item) -> {}
                url.isNotEmpty() && Modules.all.any { it.address(url) } -> {}
                else -> throw Trouble("The phone has no page for it, so it wasn't opened.")
            }
        }
        Talk.left()
        return if (a.b("play")) "It's on the screen, but it isn't something that plays on the phone." else ""
    }

    private suspend fun page(id: String, page: String, words: String): String {
        val own = when (id) {
            "settings" -> "settings" + (Catalogue.all.find { "${it.name} settings" == page && Modules.find(it.id) != null }?.let { ":${it.id}" } ?: "")
            "saved" -> "saved"
            else -> null
        }
        val m = if (own == null) room(id) else null
        clear()
        val there = main {
            if (own != null) true.also { Nav.open(own) } else m!!.shows(page, words).also { if (!it) Nav.go(m.id) }
        }
        Talk.left()
        return if (there) "" else "The phone has no page called \"$page\". The first page of ${Catalogue.of(id)?.name} is on the screen instead."
    }

    private suspend fun player(what: String, to: Double?): String {
        val m = main { Modules.all.find { it.playing != null } } ?: throw Trouble("Nothing is playing on the phone, so nothing was done.")
        // it's only quiet because they're talking: now it stays so
        if (what == "pause" && Talk.keepQuiet(m)) return "It's paused."
        return m.control(what, to) ?: throw Trouble("The phone's player can't do that.")
    }

    private suspend fun save(item: JsonObject): String = main {
        val id = item.s("id")
        when {
            id.isEmpty() || item.s("title").isEmpty() -> throw Trouble("That isn't something Saved can hold on the phone.")
            Saved.has(id) -> "It was in Saved already."
            else -> "It's in Saved now.".also { Saved.put(item) }
        }
    }

    private suspend fun write(a: JsonObject): String {
        val m = room(a.s("room"))
        clear()
        if (!m.compose(a)) throw Trouble("It couldn't be moved to ${Catalogue.of(m.id)?.name} on the phone.")
        Talk.left()
        return "It's on the phone's screen, to go on with. Nothing was sent."
    }
}

package tubcal.core

import android.content.Intent
import android.util.Log
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.launch

/** The modules on this phone. */
object Modules {
    var all: List<Module> by mutableStateOf(emptyList())
        private set

    /** The splits this copy has, by the package manager's word. */
    val splits: Set<String> by lazy {
        Core.app.packageManager.getPackageInfo(Core.app.packageName, 0).splitNames.orEmpty().map { it.substringBefore(".config") }.filter { !it.startsWith("config") }.toSet()
    }

    /** What was picked: rooms and the like, not the parts they share. */
    val here: List<Choice> get() = Catalogue.all.filter { has(it.id) }
    val rooms: List<Choice> get() = here.filter { it.room }

    fun has(id: String) = all.any { it.id == id }
    fun find(id: String): Module? = all.find { it.id == id }
    fun ofPage(page: String): Module? = all.find { page in it.pages }

    /** The three on the bar: yours, or the first there are. */
    val bar: List<Choice>
        get() {
            val rooms = rooms
            val mine = Prefs.bar.split(',').mapNotNull { id -> rooms.find { it.id == id } }
            return (mine + rooms.filter { it !in mine }).take(3)
        }

    fun init() {
        val order = Catalogue.shared + Catalogue.all.map { it.id }
        all = order.filter { it in splits }.mapNotNull { id ->
            try {
                // tubcal.videos.Videos, an object
                val c = Class.forName("tubcal.$id.${id.replaceFirstChar(Char::uppercase)}")
                c.getField("INSTANCE").get(null) as Module
            } catch (e: Throwable) {
                Log.e("tubcal", "$id couldn't be opened", e)
                null
            }
        }
        Nav.begin(all.map { it.id })
        all.forEach { m -> runCatching { m.init() }.onFailure { Log.e("tubcal", "${m.id}: init", it) } }
        Core.scope.launch {
            all.forEach { m -> launch { io { runCatching { m.start() }.onFailure { Log.e("tubcal", "${m.id}: start", it) } } } }
        }
    }

    fun openSaved(item: kotlinx.serialization.json.JsonObject): Boolean = all.any { it.openSaved(item) }
    fun link(intent: Intent): Boolean = all.any { it.link(intent) }

    /** `who` starts to sound: everything else is quiet meanwhile. */
    fun sounds(who: String) = all.forEach { it.hush(who) }
}

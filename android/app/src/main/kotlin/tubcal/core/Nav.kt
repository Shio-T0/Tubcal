// Where you are. Each room has a stack of pages of its own, so going to another and
// back finds things as they were. A page is named by a route, as on the desktop:
// `title:21` is the page `title` with `21`.
package tubcal.core

import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshots.SnapshotStateList
import java.util.concurrent.atomic.AtomicLong
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel

/** One page that's open. What it needs is kept with it until it's closed (`keep`). */
@Stable
class Entry(val route: String, val id: Long = ids.incrementAndGet()) {
    val page = route.substringBefore(':')
    val arg = route.substringAfter(':', "")

    private val kept = HashMap<String, Any>()
    private var going: CoroutineScope? = null
    val scope: CoroutineScope
        get() = going ?: CoroutineScope(SupervisorJob(Core.scope.coroutineContext[kotlinx.coroutines.Job]) + Core.scope.coroutineContext.minusKey(kotlinx.coroutines.Job) + Dispatchers.Main.immediate)
            .also { going = it }

    @Suppress("UNCHECKED_CAST")
    fun <T : Any> keep(key: String = "", make: (CoroutineScope) -> T): T = kept.getOrPut(key) { make(scope) } as T

    fun <T> load(key: String = "", fetch: suspend (again: Boolean) -> T): Load<T> = keep(key) { Load(it, fetch) }

    internal fun close() {
        // what it kept stays: it's still drawn while it leaves, and would ask for everything again
        going?.cancel()
        kept.values.forEach { (it as? AutoCloseable)?.close() }
    }

    companion object {
        private val ids = AtomicLong(System.currentTimeMillis())
    }
}

object Nav {
    const val TODAY = "today"

    // a plain map, filled by [begin]: a flow that only watches where you are may make no state of its own
    private val stacks = java.util.concurrent.ConcurrentHashMap<String, SnapshotStateList<Entry>>()

    /** The room you're in: a module's id, or `today`. */
    var room by mutableStateOf(TODAY)
        private set

    /** How deep you are, and which way the last step went: for how pages move. */
    var forward = true
        private set
    var across = false
        private set

    /** Every room's own first page, before anybody asks where you are. */
    fun begin(rooms: List<String>) = (rooms + TODAY).forEach { stack(it) }

    fun stack(id: String): SnapshotStateList<Entry> = stacks.getOrPut(id) { mutableStateListOf(Entry(id)) }
    val top: Entry get() = stack(room).last()

    /** What Back would show. None: it leaves Tubcal. */
    val before: Entry?
        get() {
            val s = stack(room)
            return if (s.size > 1) s[s.size - 2] else if (room != TODAY) stack(TODAY).last() else null
        }

    /** Said when a page that's on screen is asked for again: it goes to its top. */
    var again by mutableStateOf(0L to 0)
        private set

    /** The tab a room should be on, by its name: the room takes it as it's shown (`RoomPage`). */
    var tab by mutableStateOf<Pair<String, String>?>(null)

    /** To a room's own page, on that tab. */
    fun tab(id: String, name: String) {
        tab = id to name
        val s = stack(id)
        while (s.size > 1) s.removeAt(s.lastIndex).close()
        if (room != id) go(id)
    }

    fun open(route: String) {
        val page = route.substringBefore(':')
        // a room's own first page is the room
        if (route == TODAY || Modules.find(route)?.let { Catalogue.of(route)?.room } == true) return go(route)
        if (Modules.ofPage(page) == null && page !in OWN) return
        if (top.route == route) return
        forward = true
        across = false
        stack(room).add(Entry(route))
    }

    /** To a room, where you left it. Pressed while you're in it, back to its start. */
    fun go(id: String) {
        if (room == id) {
            val s = stack(id)
            if (s.size > 1) {
                forward = false
                across = false
                while (s.size > 1) s.removeAt(s.lastIndex).close()
            } else again = s.last().id to again.second + 1
            return
        }
        forward = true
        across = true
        room = id
    }

    /** Another page in this one's place: chapter to chapter. */
    fun replace(route: String) {
        val s = stack(room)
        forward = true
        across = false
        val old = s.last()
        s[s.lastIndex] = Entry(route)
        old.close()
    }

    fun back(): Boolean {
        val s = stack(room)
        if (s.size > 1) {
            forward = false
            across = false
            s.removeAt(s.lastIndex).close()
            return true
        }
        if (room == TODAY) return false
        forward = false
        across = true
        room = TODAY
        return true
    }

    /** Closes that page wherever it's open: what it showed is gone. */
    fun drop(page: String) = stacks.values.forEach { s ->
        s.filterIndexed { i, e -> i > 0 && e.page == page }.forEach {
            s.remove(it)
            it.close()
        }
    }

    /** The window's own pages. */
    val OWN = setOf(TODAY, "saved", "settings", "modules", "about", "find", "licences")

    /** Every page that's open, to put back if Android ends Tubcal meanwhile. */
    fun written(): Array<String> = (listOf(room) + stacks.filter { it.value.size > 1 }.flatMap { (id, s) -> listOf("#$id") + s.map { it.route } }).toTypedArray()

    fun put(written: Array<String>) {
        if (written.isEmpty() || room != TODAY || stacks.values.any { it.size > 1 }) return
        var at: SnapshotStateList<Entry>? = null
        for (w in written.drop(1)) {
            if (w.startsWith('#')) at = w.drop(1).takeIf { it == TODAY || Modules.has(it) }?.let { stack(it) }
            // its first page is there already
            else if (at != null && w != at[0].route) at.add(Entry(w))
        }
        written[0].let { if (it == TODAY || Modules.has(it)) room = it }
    }
}

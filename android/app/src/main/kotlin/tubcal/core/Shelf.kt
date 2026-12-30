// What every room shares and the core keeps: what you saved, and how far you got in
// what you play. An entry is the desktop's own shape (desktop/core/src/saved.rs), so
// the two can be kept in step.
package tubcal.core

import android.content.ContentValues
import android.database.sqlite.SQLiteDatabase
import android.database.sqlite.SQLiteOpenHelper
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.referentialEqualityPolicy
import androidx.compose.runtime.setValue
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.serialization.json.JsonObject

private object Db : SQLiteOpenHelper(Core.app, "tubcal.db", null, 1) {
    override fun onCreate(db: SQLiteDatabase) {
        db.execSQL("CREATE TABLE saved(id TEXT PRIMARY KEY, item TEXT NOT NULL, at INTEGER NOT NULL)")
        db.execSQL("CREATE TABLE places(id TEXT PRIMARY KEY, module TEXT NOT NULL, item TEXT NOT NULL, position REAL NOT NULL, duration REAL NOT NULL, at INTEGER NOT NULL)")
        db.execSQL("CREATE INDEX places_at ON places(module, at DESC)")
    }

    override fun onUpgrade(db: SQLiteDatabase, old: Int, new: Int) {}
    override fun onConfigure(db: SQLiteDatabase) {
        db.enableWriteAheadLogging()
    }
}

/** Everything you kept, from any room. */
object Saved : Shared {
    /** Newest first. */
    var items by mutableStateOf<List<JsonObject>>(emptyList(), referentialEqualityPolicy())
        private set
    private val ids = Ledger<String, Boolean>()
    private val one = Mutex()

    fun has(id: String) = ids[id] == true

    suspend fun start() {
        val all = io {
            Db.readableDatabase.rawQuery("SELECT item, at FROM saved ORDER BY at DESC", null).use { c ->
                buildList { while (c.moveToNext()) add((parse(c.getString(0)).asObj).with("saved_at" to c.getLong(1))) }
            }
        }
        main {
            items = all
            ids.putAll(all.associate { it.s("id") to true })
        }
    }

    /** Save it, or take it off, with a way back. */
    fun toggle(item: JsonObject) {
        val id = item.s("id")
        if (has(id)) {
            val old = items.find { it.s("id") == id } ?: item
            drop(id)
            Say.offer("Removed from Saved", "Undo") { put(old) }
        } else {
            put(item)
            Say.it("Saved")
        }
    }

    fun put(item: JsonObject) {
        val whole = item.with("saved_at" to (item.i("saved_at") ?: Fmt.now()))
        val id = whole.s("id")
        ids[id] = true
        items = (items.filter { it.s("id") != id } + whole).sortedByDescending { it.i("saved_at") }
        Core.scope.launch { io { one.withLock { write(whole) } } }
    }

    fun drop(id: String) {
        ids.remove(id)
        items = items.filter { it.s("id") != id }
        Core.scope.launch { io { one.withLock { Db.writableDatabase.delete("saved", "id=?", arrayOf(id)) } } }
    }

    fun change(id: String, vararg p: Pair<String, Any?>) {
        items.find { it.s("id") == id }?.let { put(it.with(*p)) }
    }

    private fun write(item: JsonObject) {
        Db.writableDatabase.insertWithOnConflict("saved", null, ContentValues().apply {
            put("id", item.s("id"))
            put("item", item.with("saved_at" to null).toString())
            put("at", item.i("saved_at") ?: 0)
        }, SQLiteDatabase.CONFLICT_REPLACE)
    }

    override val kind = "saved"
    override suspend fun all() = items.associateBy { it.s("id") }
    override suspend fun take(changes: Map<String, JsonObject?>) = main { changes.forEach { (id, item) -> if (item == null) drop(id) else put(item) } }
}

/** How far you got in a video, an episode, a film: by its id, as on the desktop (`yt:…`, `anime:<id>:<n>`). */
class Place(val id: String, val module: String, val item: JsonObject, val position: Double, val duration: Double, val at: Long) {
    val part: Float get() = if (duration > 0) (position / duration).toFloat().coerceIn(0f, 1f) else 0f

    /** Seen to the end, near enough. */
    val done: Boolean get() = part >= 0.93f
}

object Places {
    private val all = Ledger<String, Place>()
    var ready by mutableStateOf(false)
        private set
    private val one = Mutex()

    suspend fun start() {
        val rows = io {
            Db.readableDatabase.rawQuery("SELECT id, module, item, position, duration, at FROM places", null).use { c ->
                buildList { while (c.moveToNext()) add(Place(c.getString(0), c.getString(1), parse(c.getString(2)).asObj, c.getDouble(3), c.getDouble(4), c.getLong(5))) }
            }
        }
        main {
            // one put in meanwhile is newer than what was written down
            all.putAll(rows.filter { it.id !in all }.associateBy { it.id })
            ready = true
        }
    }

    operator fun get(id: String): Place? = all[id]
    fun part(id: String): Float? = all[id]?.part

    private val rooms by derivedStateOf { all.values.sortedByDescending { it.at }.groupBy { it.module } }

    /** A room's, newest first. */
    fun of(module: String): List<Place> = rooms[module].orEmpty()

    /** You're this far. Nothing is kept in a private session. */
    fun at(module: String, item: JsonObject, position: Double, duration: Double) {
        if (Prefs.private) return
        val id = item.s("id")
        // what's known of it stays when less is said
        val whole = if (item.size <= 1) all[id]?.item ?: item else item
        put(Place(id, module, whole, position, duration, Fmt.now()))
    }

    fun put(p: Place) {
        all[p.id] = p
        Core.scope.launch {
            io {
                one.withLock {
                    Db.writableDatabase.insertWithOnConflict("places", null, ContentValues().apply {
                        put("id", p.id)
                        put("module", p.module)
                        put("item", p.item.toString())
                        put("position", p.position)
                        put("duration", p.duration)
                        put("at", p.at)
                    }, SQLiteDatabase.CONFLICT_REPLACE)
                }
            }
        }
    }

    fun drop(id: String) {
        all.remove(id)
        Core.scope.launch { io { one.withLock { Db.writableDatabase.delete("places", "id=?", arrayOf(id)) } } }
    }

    fun forget(module: String) = all.values.filter { it.module == module }.forEach { drop(it.id) }

    /** A room's places, to keep in step with the computer's. */
    class Of(private val module: String, override val kind: String) : Shared {
        override suspend fun all() = Places.of(module).associate {
            it.id to of("item" to it.item, "position" to it.position, "duration" to it.duration, "at" to it.at)
        }

        override suspend fun take(changes: Map<String, JsonObject?>) = main {
            for ((id, r) in changes) {
                if (r == null) drop(id)
                // the computer says less of a thing than the room here may know
                else put(Place(id, module, JsonObject(all[id]?.item.orEmpty() + r.obj("item")), r.f("position") ?: 0.0, r.f("duration") ?: 0.0, r.i("at") ?: Fmt.now()))
            }
        }
    }
}

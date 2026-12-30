package tubcal.core

import androidx.compose.runtime.MutableState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshots.Snapshot
import java.util.concurrent.ConcurrentHashMap

/**
 * Things by their key, for pages to read and follow. Whoever reads one is told when that one
 * changes, not when any does; `values` follows them all.
 *
 * Not Compose's `mutableStateMapOf`: that one compares the whole map with what it was at every
 * change of an entry, each value with `equals`. Putting a list of 900 titles in it one by one
 * held the main thread until Android said Tubcal wasn't responding.
 */
class Ledger<K : Any, V : Any> {
    private val cells = ConcurrentHashMap<K, MutableState<V?>>()

    /** Goes up with every change, for `values`. */
    private var turn by mutableIntStateOf(0)

    // one that isn't there has a cell too, or nobody would hear of it when it comes
    private fun cell(key: K) = cells.getOrPut(key) { mutableStateOf(null) }

    operator fun get(key: K): V? = cell(key).value
    operator fun contains(key: K) = get(key) != null
    operator fun set(key: K, value: V) = putAll(mapOf(key to value))

    val values: List<V>
        get() {
            turn
            return Snapshot.withoutReadObservation { cells.values.mapNotNull { it.value } }
        }

    fun putAll(new: Map<K, V>) = change { new.forEach { (k, v) -> put(k, v) } }
    fun remove(key: K) = change { put(key, null) }
    fun clear() = replace(emptyMap())

    /** These and no others. */
    fun replace(all: Map<K, V>) = change {
        cells.keys.forEach { if (it !in all) put(it, null) }
        all.forEach { (k, v) -> put(k, v) }
    }

    private inner class Changes(var any: Boolean = false) {
        fun put(key: K, value: V?) {
            val c = cell(key)
            if (c.value == value) return
            c.value = value
            any = true
        }
    }

    private fun change(does: Changes.() -> Unit) = Snapshot.withoutReadObservation { if (Changes().apply(does).any) turn++ }
}

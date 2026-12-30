package tubcal.core

import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.snapshots.Snapshot
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class LedgerTest {
    private var compared = 0

    private inner class Title(val id: Int, val words: String) {
        override fun equals(other: Any?) = other is Title && other.id == id && other.words == words.also { compared++ }
        override fun hashCode() = id
    }

    private fun list(words: String) = (1..900).associateWith { Title(it, words) }

    /** What reading `read` depends on: whether `change` reaches it. */
    private fun hears(read: () -> Unit, change: () -> Unit): Boolean {
        val seen = HashSet<Any>()
        val s = Snapshot.takeSnapshot { seen += it }
        s.enter(read)
        s.dispose()
        var hit = false
        val h = Snapshot.registerApplyObserver { changed, _ -> if (changed.any { it in seen }) hit = true }
        Snapshot.withMutableSnapshot(change)
        h.dispose()
        return hit
    }

    @Test fun `a long list is compared once each`() {
        val l = Ledger<Int, Title>()
        l.replace(list("a"))
        compared = 0
        l.replace(list("b"))
        assertEquals("b", l[900]?.words)
        assertTrue("$compared comparisons", compared <= 2 * 900)
    }

    @Test fun `only its own readers hear of a change`() {
        val l = Ledger<Int, String>()
        l.putAll(mapOf(1 to "a", 2 to "b"))
        assertTrue(hears({ l[1] }) { l[1] = "c" })
        assertFalse(hears({ l[1] }) { l[2] = "d" })
        assertTrue(hears({ l.values }) { l[2] = "e" })
        assertFalse(hears({ l.values }) { l[2] = "e" })
    }

    @Test fun `one that isn't there yet is heard of when it comes and goes`() {
        val l = Ledger<Int, String>()
        assertFalse(7 in l)
        assertTrue(hears({ l[7] }) { l[7] = "a" })
        assertTrue(hears({ 7 in l }) { l.remove(7) })
        assertEquals(emptyList<String>(), l.values)
    }

    @Test fun `replace leaves only what it was given`() {
        val l = Ledger<Int, String>()
        val all by derivedStateOf { l.values.sorted() }
        l.putAll(mapOf(1 to "a", 2 to "b"))
        assertEquals(listOf("a", "b"), all)
        l.replace(mapOf(2 to "c", 3 to "d"))
        assertEquals(listOf("c", "d"), all)
        l.clear()
        assertEquals(emptyList<String>(), all)
    }

    @Test fun `written from many threads nothing is lost`() {
        val l = Ledger<Int, Int>()
        (0 until 8).map { t -> Thread { repeat(200) { l[t * 200 + it] = it } }.apply { start() } }.forEach { it.join() }
        assertEquals(1600, l.values.size)
    }
}

// A title that's open: what AniList says of it and what the sources have, each shown as
// soon as it's there.
package tubcal.read

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import tubcal.core.*

internal class Opening(val key: String, private val scope: CoroutineScope) {
    /** What was known before anybody was asked. */
    var known by mutableStateOf<Book?>(null)
        private set
    var about by mutableStateOf<About?>(null)
        private set
    var opened by mutableStateOf<Opened?>(null)
        private set

    /** Its AniList title; 0 for a file that's none. */
    var media by mutableLongStateOf(key.substringAfter("anilist:", "").toLongOrNull() ?: 0)
        private set

    /** The sources are being asked: with nothing to read yet, or behind what's shown. */
    var looking by mutableStateOf(false)
        private set
    var seeking by mutableStateOf(false)
        private set

    /** Why AniList says nothing of it; `trouble`: and nothing else is known. */
    var quiet by mutableStateOf<String?>(null)
        private set
    var trouble by mutableStateOf<String?>(null)
        private set

    /** "5 on the way". */
    var coming by mutableStateOf("")
        private set

    /** A file whose lasting key is another. */
    var moved by mutableStateOf<String?>(null)
        private set
    val titled = key.startsWith("anilist:")
    val book get() = opened?.book
    val busy get() = looking || asking
    private var asking by mutableStateOf(false)
    private var seen = 0L
    private var late: Job? = null
    private var counting: Job? = null

    init {
        scope.launch {
            known = Lib.ask("known", "key" to key).let { if (it is JsonObject) it.to<Book>() else null }
            when {
                !titled -> read()
                // enough is known to ask both at once
                known?.whole == true -> {
                    launch { learn() }
                    read()
                }
                else -> {
                    learn()
                    if (trouble == null) read()
                }
            }
        }
    }

    /** AniList once more, after it said nothing. */
    fun ask() {
        if (!asking && media > 0) scope.launch { learn() }
    }

    /** Pulled down: both once more. */
    fun again() {
        if (busy) return
        scope.launch {
            if (media > 0) launch { learn(true) }
            read(force = true)
        }
    }

    private suspend fun learn(anew: Boolean = false) {
        asking = true
        trouble = null
        quiet = null
        try {
            if (anew) tubcal.anilist.AniList.forget()
            about = Lists.about(media)
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            android.util.Log.w("tubcal", "read", e)
            // what's known has to do
            if (known == null && about == null) trouble = e.words() else quiet = e.words()
        } finally {
            asking = false
        }
    }

    /** Its chapters, from the source it's read from; `all` asks every source for it again. */
    private suspend fun read(force: Boolean = false, all: Boolean = false) {
        looking = true
        try {
            val now = Lib.ask("book", "key" to key, "force" to force, "again" to all, "seen" to seen).to<Opened>()
            took(now)
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            // the chapters that were there are still good
            if (book == null) {
                if (titled || about != null) opened = Opened("trouble", said = e.words()) else trouble = e.words()
            }
        } finally {
            looking = false
        }
    }

    private suspend fun took(now: Opened) {
        opened = now
        val b = now.book
        if (b != null) {
            seen = b.seen
            if (b.key != key) {
                moved = b.key
                return
            }
            Desk.lay()
            count()
        }
        if (!titled && b != null && media == 0L) scope.launch { name(b) }
        if (now.old) behind() else follow()
    }

    /** Which title a file is. */
    private suspend fun name(b: Contents) = try {
        val id = Lists.match(b)
        if (id > 0) {
            media = id
            about = Lists.about(id)
        }
        Unit
    } catch (e: CancellationException) {
        throw e
    } catch (e: Exception) {
        android.util.Log.w("tubcal", "read", e)
        Unit
    }

    /** That isn't the title it is. */
    fun another() {
        scope.launch {
            Lib.ask("match", "key" to key, "found" to emptyList<Any>())
            media = 0
            about = null
        }
    }

    /** The sources again, while the page is read: only the menu changes. */
    private fun behind() {
        scope.launch {
            seeking = true
            try {
                val now = Lib.ask("book", "key" to key, "force" to false, "again" to true, "seen" to seen).to<Opened>()
                opened = opened?.copy(offers = now.offers, asked = now.asked, silent = now.silent, old = false)
                follow()
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                android.util.Log.w("tubcal", "read", e)
            } finally {
                seeking = false
            }
        }
    }

    /** A source slower than the others may still answer: what it has joins the menu, or is read from when nobody else had it. */
    private fun follow() {
        late?.cancel()
        if (opened?.silent.isNullOrEmpty()) return
        late = scope.launch {
            repeat(12) {
                delay(4000)
                val l = Lib.ask("late", "key" to key).let { if (it is JsonNull) null else it.to<Late>() } ?: return@launch
                val o = opened ?: return@launch
                if (l.silent != o.silent) {
                    opened = o.copy(offers = l.offers, silent = l.silent)
                    if (o.state == "none" && l.offers.any { it.chapters > 0 }) return@launch scope.launch { read() }.let {}
                }
                if (l.silent.isEmpty()) return@launch
            }
        }
    }

    /** A chapter read or marked meanwhile, or one that's downloaded: the page as it is now. */
    suspend fun refresh(fresh: Boolean = false) {
        val was = book ?: return
        val now = try {
            Lib.ask("page", "key" to key, "seen" to seen, "fresh" to fresh).to<Contents>()
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            return
        }
        // another source was chosen while this was asked
        if (book?.from == was.from) opened = opened?.copy(book = now)
    }

    fun search() {
        if (!busy) scope.launch { read(all = true) }
    }

    /** Read from this one from now on. */
    fun choose(from: String) {
        if (looking || from == book?.from) return
        scope.launch {
            looking = true
            try {
                took(Lib.ask("choose", "key" to key, "from" to from, "seen" to seen).to())
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                Say.bad(e.words())
            } finally {
                looking = false
            }
        }
    }

    fun download(what: String, ids: List<String> = emptyList()) = does {
        Say.it(Lib.ask("download", "key" to key, "what" to what, "ids" to ids).text())
    }

    fun undownload(ids: List<String>) = does { Lib.ask("undownload", "key" to key, "ids" to ids) }

    // not the page's own: it's done though you leave
    private fun does(it: suspend () -> Unit): Unit = Core.scope.launch {
        try {
            it()
            Desk.lay()
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            Say.bad(e.words())
        }
        count(true)
    }.let {}

    /** What's here of it and what's on its way, for as long as something is. */
    private fun count(changed: Boolean = false) {
        counting?.cancel()
        counting = scope.launch {
            var turn = changed
            while (true) {
                val from = book?.from ?: return@launch
                val left = runCatching { Lib.ask("downloads").to<List<Loaded>>() }.getOrDefault(emptyList()).firstOrNull { it.from == from }?.waiting ?: 0
                turn = turn || coming.isNotEmpty() || left > 0
                coming = if (left > 0) "$left on the way" else ""
                if (turn) refresh(fresh = true)
                turn = false
                if (left == 0) return@launch
                delay(2000)
            }
        }
    }
}

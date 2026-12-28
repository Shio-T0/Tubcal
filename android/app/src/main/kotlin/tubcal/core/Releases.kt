// New versions and modules, from the repository's GitHub releases: the ones the
// desktop updates from. A release has tubcal-android.json, the list of its APKs with
// their sizes and SHA-256 (android/tools/bundle.py writes it).
//
// A module always comes from the release this copy is; a new version brings the base
// and every module that's here, in one go. The new version downloads in the
// background and goes in while Tubcal is closed, or when you press Restart.
package tubcal.core

import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.util.Log
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.io.File
import java.security.MessageDigest
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.serialization.json.JsonElement
import tubcal.BuildConfig

class Release(val version: String, val code: Int, private val base: String, private val list: JsonElement) {
    class Piece(val name: String, val url: String, val size: Long, val sha256: String)

    fun piece(id: String): Piece? = list.obj("files").at(id).takeIf { it.has("name") }?.let { Piece(id, "$base/${it.s("name")}", it.i("size") ?: 0, it.s("sha256")) }

    /** What these modules come to, with what they bring. */
    fun size(parts: Collection<String>): Long = parts.sumOf { piece(it)?.size ?: 0 }
}

/** What's being put in or taken out. */
class Work(val words: String, val part: Float?)

object Releases {
    private const val REPO = "https://github.com/Shio-T0/Tubcal"
    private const val API = "https://api.github.com/repos/Shio-T0/Tubcal"
    private const val LIST = "tubcal-android.json"
    private const val EVERY = 6 * 3600L

    private val feed: String? get() = Prefs.feed.takeIf { BuildConfig.DEBUG && it.isNotEmpty() }
    private val repo get() = feed ?: REPO

    /** This copy's own release: where its modules are. Null until it's been read. */
    var mine by mutableStateOf<Release?>(null)
        private set
    var work by mutableStateOf<Work?>(null)
        private set
    private var job: Job? = null

    /** A newer version, on this phone and checked. */
    var ready by mutableStateOf<Release?>(null)
        private set
    var looking by mutableStateOf(false)
        private set
    private val one = Mutex()
    private val folder get() = File(Core.app.filesDir, "update")

    private suspend fun release(version: String): Release {
        val base = "$repo/releases/download/desktop-v$version"
        val list = Net.json("$base/$LIST")
        if (list.s("version") != version) throw Trouble("The release's list couldn't be read.")
        return Release(version, list.int("code"), base, list)
    }

    suspend fun own(): Release = mine ?: try {
        release(BuildConfig.VERSION_NAME)
    } catch (e: Trouble) {
        throw Trouble("This version (${BuildConfig.VERSION_NAME}) isn't among Tubcal's releases, so its modules can't be fetched.")
    }.also { mine = it }

    private suspend fun fetch(r: Release, parts: Collection<String>, to: File, told: (Float) -> Unit = {}): Map<String, File> {
        val pieces = parts.map { r.piece(it) ?: throw Trouble("The release has no ${Catalogue.of(it)?.name ?: it}.") }
        val whole = pieces.sumOf { it.size }.coerceAtLeast(1)
        var before = 0L
        return pieces.associate { p ->
            val f = File(to, "${p.name}.apk")
            if (!(f.length() == p.size && sha(f) == p.sha256)) {
                Net.download(p.url, f) { n, _ -> told((before + n).toFloat() / whole) }
                if (f.length() != p.size || sha(f) != p.sha256) {
                    f.delete()
                    throw Trouble("What was downloaded isn't what the release says it is, so it was thrown away.")
                }
            }
            before += p.size
            told(before.toFloat() / whole)
            p.name to f
        }
    }

    private suspend fun sha(f: File): String = io {
        val d = MessageDigest.getInstance("SHA-256")
        f.inputStream().use { s ->
            val b = ByteArray(1 shl 16)
            while (true) {
                val n = s.read(b)
                if (n < 0) break
                d.update(b, 0, n)
            }
        }
        d.digest().joinToString("") { "%02x".format(it) }
    }

    // ── modules ─────────────────────────────────────────────────────────────

    /** Make this phone have these modules and no others. `forget`: what the ones that go kept, too. */
    fun arrange(chosen: Collection<String>, forget: Collection<String> = emptyList(), done: () -> Unit = {}) {
        if (work != null) return
        val want = Catalogue.parts(chosen).toSet()
        val have = Modules.splits.filter { it in Catalogue.shared || Catalogue.of(it) != null }.toSet()
        val add = want - have
        val drop = have - want
        if (add.isEmpty() && drop.isEmpty()) return done()
        job = Core.scope.launch {
            val dir = File(Core.app.cacheDir, "modules")
            try {
                work = Work("Reading the list", null)
                val files = if (add.isEmpty()) emptyMap() else {
                    val r = own()
                    fetch(r, Catalogue.parts(add).filter { it in add } + (add - Catalogue.parts(add).toSet()), dir) { work = Work("Downloading", it) }
                }
                work = Work(if (add.isEmpty()) "Taking it off" else "Putting it in", null)
                for (id in forget) Modules.find(id)?.let { m ->
                    m.forget()
                    io {
                        Core.folder(id).gone()
                        Core.cache(id).gone()
                    }
                    Places.forget(id)
                    Choices(id).forget()
                }
                done()
                Installer.put(files, drop)
                io { dir.gone() }
                Installer.again(Core.app)
            } catch (e: Throwable) {
                Say.failed(e)
            } finally {
                work = null
            }
        }
    }

    fun stop() {
        job?.cancel()
        work = null
    }

    // ── new versions ────────────────────────────────────────────────────────

    /** Look for a newer version, and fetch it. True: there's one, ready to go in. */
    suspend fun look(asked: Boolean = false): Boolean = one.withLock {
        if (ready != null) return true
        if (!asked && (!Prefs.updates || feed == null && Fmt.now() - Prefs.lookedAt < EVERY)) return false
        looking = true
        try {
            // the newest that has something for Android; "latest" on GitHub is the old phone app's
            val list = Net.json("${feed ?: API}/releases?per_page=10").asList.objs()
            Prefs.lookedAt = Fmt.now()
            val newest = list.filter { !it.b("draft") && !it.b("prerelease") && it.list("assets").objs().any { a -> a.s("name") == LIST } }
                .mapNotNull { it.s("tag_name").removePrefix("desktop-v").takeIf { v -> Regex("\\d+\\.\\d+\\.\\d+").matches(v) } }
                .maxByOrNull(::code) ?: return false
            if (code(newest) <= BuildConfig.VERSION_CODE) return false
            if (!asked && !Prefs.updatesAnywhere && metered()) return false
            val r = release(newest)
            if (list.isEmpty() || r.code != code(newest)) return false
            val dir = File(folder, newest)
            io { folder.listFiles()?.forEach { if (it.name != newest) it.gone() } }
            fetch(r, listOf("base") + Modules.splits.filter { r.piece(it) != null }, dir)
            ready = r
            true
        } finally {
            looking = false
        }
    }

    fun code(v: String): Int = v.split('.').mapNotNull(String::toIntOrNull).let { if (it.size == 3) it[0] * 1_000_000 + it[1] * 1_000 + it[2] else 0 }

    /** Put the new version in. Android ends Tubcal for it. */
    suspend fun put(quietly: Boolean) {
        val r = ready ?: return
        val files = File(folder, r.version).listFiles().orEmpty().associateBy { it.nameWithoutExtension }
        if ("base" !in files) {
            ready = null
            return
        }
        Installer.put(files, quietly = quietly)
    }

    /** You asked for it. It goes on when you leave the page meanwhile. */
    fun putIn() = Core.scope.launch { put(quietly = false) }.let {}

    /** It may go in by itself now: nobody is looking, and nothing sounds. */
    fun quiet(): Boolean = Installer.silent && Installer.allowed && !Core.shown && Modules.all.none { it.playing?.paused == false }

    fun tidy() {
        runCatching { folder.gone() }.onFailure { Log.w("tubcal", "tidy", it) }
    }

    fun metered(): Boolean {
        val c = Core.app.getSystemService(ConnectivityManager::class.java)
        return c.getNetworkCapabilities(c.activeNetwork)?.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED) != true
    }
}

// Your AniList account, for the rooms that use it (Anime, Read), and what they ask of
// AniList. The asking is the desktop's own (native/anilist): a room gives a path and
// gets the same answer the desktop's rooms do.
package tubcal.anilist

import android.net.Uri
import androidx.annotation.Keep
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import tubcal.core.Core
import tubcal.core.Entry
import tubcal.core.Module
import tubcal.core.Modules
import tubcal.core.Rust
import tubcal.core.Say
import tubcal.core.SigningIn
import tubcal.core.Trouble
import tubcal.core.asObj
import tubcal.core.b
import tubcal.core.main
import tubcal.core.of
import tubcal.core.s
import tubcal.core.text
import tubcal.core.words

@Keep
object Lib : Rust("anilist") {
    external override fun open(context: android.content.Context, state: String, cache: String): String
    external override fun call(what: String, body: String): String
}

object Anilist : Module {
    override val id = "anilist"
    override val pages = setOf("anilist")

    override suspend fun start() = AniList.look()

    @Composable override fun Page(entry: Entry) = LinkPage()
    @Composable override fun Settings() = Account()
}

/** Whose account it is: the parts the rooms use. */
class Me(val id: Long, val name: String, val face: String, val format: String, val all: JsonObject)

object AniList {
    /** Known: whether there's an account at all. */
    var known by mutableStateOf(false)
        private set
    var connected by mutableStateOf(false)
        private set

    /** The client of your own that AniList wants every app's user to make. */
    var configured by mutableStateOf(false)
        private set
    var client by mutableStateOf("")
        private set
    var redirect by mutableStateOf("")
        private set
    var me by mutableStateOf<Me?>(null)
        private set

    /** Goes up when somebody signs in or out: a room asks again. */
    var turn by mutableIntStateOf(0)
        private set
    var waiting by mutableStateOf(false)
        private set

    suspend fun look() {
        val st = Lib.ask("status").asObj
        val now = st.b("connected")
        main {
            configured = st.b("configured")
            client = st.s("client")
            redirect = st.s("redirect")
            val changed = known && now != connected
            connected = now
            known = true
            if (!now) me = null
            if (changed) turn++
        }
        if (now) viewer()
    }

    /** You, as AniList has you. */
    suspend fun viewer(): Me? {
        if (!connected) return null
        me?.let { return it }
        val v = Lib.ask("account").asObj
        val m = Me(v.s("id").toLong(), v.s("name"), v.s("avatar"), v.s("score_format").ifEmpty { "POINT_10" }, v)
        main { me = m }
        return m
    }

    /** A setting of the account changed: how scores are written, how titles are. */
    suspend fun again() {
        main { me = null }
        viewer()
    }

    /** `path` as the desktop's rooms ask it: `/anime/media/21`. */
    suspend fun get(path: String, vararg q: Pair<String, Any?>): JsonElement {
        val asked = q.filter { it.second != null && it.second.toString().isNotEmpty() }.joinToString("&") { "${it.first}=${Uri.encode(it.second.toString())}" }
        return Lib.ask("get", "path" to if (asked.isEmpty()) path else "$path?$asked")
    }

    suspend fun post(path: String, vararg b: Pair<String, Any?>): JsonElement = Lib.ask("post", "path" to path, "body" to of(*b))
    suspend fun post(path: String, b: JsonObject): JsonElement = Lib.ask("post", "path" to path, "body" to b)
    suspend fun delete(path: String): JsonElement = Lib.ask("delete", "path" to path)

    /** The next asking goes to AniList itself. */
    suspend fun forget() {
        Lib.ask("forget")
    }

    /** This far in an episode: AniList counts it from four fifths on. */
    suspend fun watched(id: String, position: Double, duration: Double) {
        Lib.ask("watched", "id" to id, "position" to position, "duration" to duration)
    }

    // ── signing in ──────────────────────────────────────────────────────────

    suspend fun use(id: String, secret: String) {
        Lib.ask("credentials", "client_id" to id.trim(), "client_secret" to secret.trim())
        look()
    }

    /** AniList asks you in the browser, and answers on an address of this phone. */
    fun signIn(done: () -> Unit = {}) = Core.scope.launch {
        if (waiting) return@launch
        waiting = true
        try {
            val url = Lib.ask("login").text()
            val ok = SigningIn.wait("AniList", url, "anilist") { Lib.ask("status").b("connected") }
            Lib.ask("cancel")
            if (ok) {
                look()
                Say.it("AniList is connected")
                done()
            }
        } catch (e: Exception) {
            Say.bad(e.words())
        } finally {
            waiting = false
        }
    }.let {}

    /** The account the computer is signed in to, over the paired link. */
    suspend fun borrow() {
        val c = Modules.all.firstOrNull { it.lends }?.borrow("anilist") ?: throw Trouble("The computer isn't signed in to AniList.")
        Lib.ask("adopt", "client" to c.s("client"), "token" to c.s("token"), "until" to c["until"])
        look()
    }

    fun signOut() = Core.scope.launch {
        Lib.ask("leave", JsonNull)
        look()
        Say.it("Signed out of AniList")
    }.let {}
}

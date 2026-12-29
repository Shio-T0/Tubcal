// The Chat room: conversations over Matrix. Its Rust half (native/chat) is the desktop
// room's own client: the accounts, the encryption, what's kept, and what each line of a
// conversation says. Everything it keeps is encrypted, with a key of the phone's own.
package tubcal.chat

import android.content.Intent
import androidx.annotation.Keep
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.core.app.NotificationCompat
import androidx.core.app.Person
import androidx.core.app.RemoteInput
import androidx.core.graphics.drawable.IconCompat
import java.io.File
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.decodeFromJsonElement
import tubcal.R
import tubcal.core.*
import tubcal.ui.Window

@Keep
object Lib : Rust("chat") {
    external override fun open(context: android.content.Context, state: String, cache: String): String
    external override fun call(what: String, body: String): String
}

internal inline fun <reified T> JsonElement.to(): T = Loose.decodeFromJsonElement(this)

@Serializable
data class Account(
    val id: String, val user: String = "", val name: String = "", val home: String = "", val face: String = "", val state: String = "", val bad: Boolean = false,
    /** Its server ended the session. */
    val out: Boolean = false,
    /** This phone isn't confirmed in it yet. */
    val waits: Boolean = false, val confirmed: Boolean = false, val recovery: String = "",
)

/** The one thing worth doing about your accounts. */
@Serializable
data class Banner(val kind: String = "", val account: String = "", val user: String = "", val words: String = "", val act: String = "")

/** A conversation in the list. */
@Serializable
data class Conv(
    val key: String, val name: String = "", val face: String = "", val crest: String = "", val who: String = "", val words: String = "", val draft: Boolean = false,
    @SerialName("when") val time: String = "", val at: Long = 0, val unread: Int = 0, val mentions: Int = 0, val loud: Int = 0, val new: Boolean = false, val marked: Boolean = false,
    val pinned: Boolean = false, val low: Boolean = false, val ring: String = "all", val direct: Boolean = false, val encrypted: Boolean = false, val going: Int = 0, val whose: String = "", val people: Int = 0,
) {
    fun open() = Nav.open("chat-talk:$key")
}

/** An invitation. */
@Serializable
data class Ask(val key: String, val name: String = "", val face: String = "", val crest: String = "", val words: String = "", val topic: String = "", val direct: Boolean = false, val space: Boolean = false, val whose: String = "")

@Serializable
data class Space(val key: String, val name: String = "", val face: String = "", val crest: String = "", val new: Int = 0, val rooms: Int = 0)

@Serializable
data class Listed(val rows: List<Conv> = emptyList(), val asks: List<Ask> = emptyList(), val spaces: List<Space> = emptyList(), val known: Int = 0, val unread: Int = 0, val came: Int = 0)

@Serializable
data class Sign(val sign: String, val name: String = "")

/** A check that's going on, between two devices. */
@Serializable
data class Check(val account: String = "", val user: String = "", val name: String = "", val own: Boolean = false, val stage: String = "", val signs: List<Sign> = emptyList(), val why: String = "")

/** What stays on this phone alone stays the careful way until you say otherwise. */
object Set {
    private val c = Choices("chat")

    var receipts by c("receipts", false)
    var typing by c("typing", false)
    var strict by c("strict", true)
    var strip by c("strip", true)
    var invites by c("invite_pictures", false)
    var notify by c("notify", "all")
    var words by c("notify_words", false)

    /** "auto", "slips" or "column". */
    var look by c("look", "auto")
    var size by c("size", 14)
    var pond by c("pond", true)

    /** Accounts whose reminder about a recovery key was put away. */
    var later by c("later", "")

    /** While Tubcal is closed: "push" keeps the connection open, "15" looks every quarter of an hour, "off" doesn't. Empty: not asked yet. */
    var closed by c("closed", "")

    /** The room opens with the phone's own lock. */
    var lock by c("lock", false)

    /** When it last heard from the servers. */
    var heard by c("heard", 0L)

    val all: JsonObject
        get() = of(
            "receipts" to receipts, "typing" to typing, "strict" to strict, "strip" to strip, "invite_pictures" to invites, "notify" to notify, "notify_words" to (words && !lock), "look" to look,
            "later" to later.split('\n').filter { it.isNotEmpty() },
        )

    /** How large a message's words are drawn. */
    val scale get() = size / 14f
}

/** The room as it stands. */
object Desk {
    /** The vault couldn't be opened. */
    var trouble by mutableStateOf("")
    var accounts by mutableStateOf<List<Account>?>(null)
        private set
    var banner by mutableStateOf<Banner?>(null)
        private set

    /** Every conversation, for Today, the bar, notices and what's shared with you. */
    var all by mutableStateOf(Listed())
        private set
    var count by mutableIntStateOf(0)
        private set

    /** Goes up when a conversation came, went or changed. */
    var turn by mutableIntStateOf(0)
        private set
    var check by mutableStateOf<Check?>(null)

    val push get() = Set.closed == "push"
    val awake get() = Core.shown || push

    suspend fun who() {
        val v = Lib.ask("accounts")
        val l = v.list("all").to<List<Account>>()
        main {
            accounts = l
            banner = v.obj("banner").takeIf { it.has("kind") }?.to()
            Waiter.want("chat", "messages", push && l.isNotEmpty())
        }
    }

    suspend fun lay() {
        val l = Lib.ask("list", "filter" to "all").to<Listed>()
        val n = Lib.ask("count").text().toIntOrNull() ?: 0
        main {
            all = l
            count = n
            Chat.read(l)
        }
    }

    private var soon: Job? = null

    fun changed() = Core.ui {
        if (soon?.isActive == true) return@ui
        soon = Core.scope.launch {
            delay(90)
            turn++
            lay()
        }
    }

    /** Asks for something and says so if it can't be done. */
    fun act(what: String, vararg p: Pair<String, Any?>, then: suspend (JsonElement) -> Unit = {}): Unit = Core.scope.launch { then(Lib.ask(what, *p)) }.let {}

    /** A Matrix address, pressed somewhere: a person, a conversation or a room to look at. */
    fun goes(to: String, from: String = ""): Unit = Core.scope.launch {
        val v = Lib.ask("goes", "to" to to, "from" to from)
        when (v.s("kind")) {
            "person" -> Nav.open("chat-person:${v.s("account")}|\u001f${v.s("id")}")
            "here" -> {
                Talking.seek = v.s("event")
                Nav.open("chat-talk:${v.s("key")}")
            }
            "room" -> Nav.open("chat-room:${v.s("account")}\u001f${v.s("address")}\u001f${v.list("via").texts().joinToString(",")}")
            else -> Say.bad("That isn't an address Chat knows.")
        }
    }.let {}
}

/** What another app gave to send. */
class Given(i: Intent) {
    val text = listOf(i.getStringExtra(Intent.EXTRA_SUBJECT), i.getStringExtra(Intent.EXTRA_TEXT)).mapNotNull { it?.trim()?.takeIf(String::isNotEmpty) }.distinct().joinToString("\n")

    @Suppress("DEPRECATION")
    val files: List<android.net.Uri> = if (i.action == Intent.ACTION_SEND_MULTIPLE) i.getParcelableArrayListExtra<android.net.Uri>(Intent.EXTRA_STREAM).orEmpty().take(10) else listOfNotNull(i.getParcelableExtra(Intent.EXTRA_STREAM))

    companion object {
        var it by mutableStateOf<Given?>(null)
    }
}

/** Chat carries the letters of another room (a game's moves) in a conversation you already have. */
private object Letters : Carrier {
    override suspend fun reach(): Pair<String?, List<JsonObject>> {
        val a = Desk.accounts
        val trouble = when {
            Desk.trouble.isNotEmpty() -> Desk.trouble
            a == null -> "Chat is still opening. Try again in a moment."
            a.isEmpty() -> "You aren't signed in to Chat yet. It needs a Matrix account, and so does your friend."
            Set.lock && !Door.open -> "Chat is locked. Open it first."
            else -> null
        }
        return trouble to if (trouble != null) emptyList() else Lib.ask("friends").asList.objs().map { it.with("talk" to it.s("key")) }
    }

    override suspend fun send(talk: String, body: JsonElement, words: String?) {
        Chat.awake { Lib.ask("letter", "key" to talk, "body" to body, "words" to words) }
    }

    override suspend fun look(talk: String): List<JsonObject> = Lib.ask("letters in", "key" to talk).asList.objs().map { posted(it) }

    fun posted(l: JsonObject) = l.with("talk" to l.s("key"))
}

object Chat : Module {
    override val id = "chat"
    override val pages = setOf("chat", "chat-talk", "chat-about", "chat-person", "chat-new", "chat-room", "chat-inside", "chat-sign", "chat-account", "chat-video", "chat-give", "chat-find", "chat-key")
    override val note get() = if (Desk.count > 0) "${Desk.count.coerceAtMost(99)}" else ""

    private const val CHANNEL = "chat"
    private val up = CompletableDeferred<Unit>()

    /** Files that were opened, in the clear. They don't outlast the time they're wanted. */
    val parts get() = File(Core.cache("chat"), "parts")

    override fun pictures(to: coil3.ComponentRegistry.Builder) {
        to.chat()
    }

    override fun init() {
        Post.carrier = Letters
    }

    override suspend fun start() {
        Notices.channel(CHANNEL, "Messages", android.app.NotificationManager.IMPORTANCE_HIGH)
        parts.deleteRecursively()
        Lib.ask("choices", Set.all)
        Lib.on(Core.scope) { heard(it) }
        if (Core.shown || Set.heard == 0L) Set.heard = Fmt.now()
        Lib.ask("since", "at" to Set.heard)
        if (!Desk.awake) Lib.ask("rest", "on" to true)
        Lib.ask("letters", "on" to (Post.reader != null))
        val v = Lib.ask("begin")
        main { Desk.trouble = v.s("trouble") }
        up.complete(Unit)
        Desk.who()
        Desk.lay()
        main { follow() }
    }

    /** The connections go while Tubcal is in front, or always when messages should come straight away. */
    private fun follow() {
        Core.scope.launch {
            snapshotFlow { Set.all }.collectLatest {
                if (Lib.ask("choices", it).b("restart")) Lib.ask("restart")
                Desk.changed()
                Desk.who()
            }
        }
        Core.scope.launch {
            var first = true
            snapshotFlow { Desk.awake }.collectLatest { on ->
                if (on) {
                    // what came while it rested is in the list; only what comes now is told
                    if (!first) Lib.ask("since", "at" to Fmt.now())
                    first = false
                    Lib.ask("rest", "on" to false)
                    while (true) {
                        Set.heard = Fmt.now()
                        delay(60_000)
                    }
                } else {
                    first = false
                    delay(15_000)
                    Set.heard = Fmt.now()
                    Lib.ask("rest", "on" to true)
                }
            }
        }
        Core.scope.launch { snapshotFlow { Set.closed }.collectLatest { Desk.who() } }
        Core.scope.launch {
            snapshotFlow { Core.shown }.collectLatest {
                if (it) return@collectLatest
                delay(60_000)
                Door.open = false
                // nothing that was opened stays lying about
                if (Nav.top.page != "chat-video") io { parts.deleteRecursively() }
            }
        }
    }

    private suspend fun heard(e: JsonObject) {
        when (e.s("what")) {
            "accounts" -> {
                Desk.who()
                Desk.changed()
            }
            "list" -> Desk.changed()
            "identities" -> Desk.who()
            "check" -> Desk.check = Lib.ask("check").takeIf { it !is JsonNull }?.to()
            "notice" -> tell(e)
            "say" -> if (Core.shown) Say.it(e.s("words"))
            "ripple" -> if (Core.shown) Water.ring(e.b("mine"))
            "web" -> Core.scope.launch { Joining.page(e.s("url")) }
            "letters" -> Post.reader?.let { r -> Core.scope.launch { r.came(e.list("all").objs().map { Letters.posted(it) }) } }
            "unsent" -> Post.reader?.let { r -> Core.scope.launch { r.unsent(e.s("key"), e.s("why")) } }
        }
    }

    // ── notices ──

    /** What each conversation's notice says, until it's read. */
    private val told = HashMap<String, MutableList<NotificationCompat.MessagingStyle.Message>>()
    private fun tag(key: String) = "chat:$key"

    /** Conversations that were read, here or on another device: their notices go. */
    fun read(l: Listed) {
        if (told.isEmpty()) return
        val waits = l.rows.filter { it.unread > 0 || it.marked }.map { it.key } + l.asks.map { it.key }
        told.keys.filter { it !in waits }.forEach { gone(it) }
    }

    fun gone(key: String) {
        told.remove(key)
        Notices.gone(tag(key))
        if (told.isEmpty()) Notices.gone("chat")
    }

    private suspend fun tell(e: JsonObject) {
        val key = e.s("key")
        val top = Nav.top
        if (Core.shown && (!Set.lock || Door.open) && Nav.room == id && (top.page == "chat" || top.page == "chat-talk" && top.arg == key)) return
        if (!Notices.allowed) return
        val route = "chat-talk:$key"
        if (Set.lock) return Notices.show(tag(key), Notices.make(CHANNEL, "Chat", "A new message", "chat").setCategory(NotificationCompat.CATEGORY_MESSAGE).setGroup("chat").build().also { told.getOrPut(key) { mutableListOf() } })
        if (e.b("invite")) {
            told.getOrPut(key) { mutableListOf() }
            return Notices.show(tag(key), Notices.make(CHANNEL, e.s("title"), e.s("words"), route).setGroup("chat").build())
        }
        val conv = Desk.all.rows.find { it.key == key }
        val face = conv?.face?.takeIf { it.isNotEmpty() }?.let { withTimeoutOrNull(3_000) { runCatching { Drawn.round(it) }.getOrNull() } }
        val who = Person.Builder().setName(e.s("who").ifEmpty { "Somebody" }).setKey(e.s("who")).apply { if (face != null && e.b("direct")) setIcon(IconCompat.createWithBitmap(face)) }.build()
        val all = told.getOrPut(key) { mutableListOf() }
        // messages whose words aren't shown are counted, not said one after another
        val one = "A new message"
        val before = all.lastOrNull()?.takeIf { it.person?.key == who.key }?.text?.toString().orEmpty()
        val n = if (e.s("words") != one) 1 else if (before == one) 2 else (Regex("(\\d+) new messages").matchEntire(before)?.groupValues?.get(1)?.toInt() ?: 0) + 1
        if (n > 1) all.removeAt(all.lastIndex)
        all += NotificationCompat.MessagingStyle.Message(if (n > 1) "$n new messages" else e.s("words"), System.currentTimeMillis(), who)
        put(key, e.b("direct"), e.s("room"), face, all, false)
        if (told.size > 1) Notices.show(
            "chat", Notices.make(CHANNEL, "Chat", Fmt.many(told.size, "conversation"), "chat").setGroup("chat").setGroupSummary(true).setGroupAlertBehavior(NotificationCompat.GROUP_ALERT_CHILDREN).build(),
        )
    }

    private fun put(key: String, direct: Boolean, room: String, face: android.graphics.Bitmap?, all: List<NotificationCompat.MessagingStyle.Message>, quiet: Boolean) {
        val style = NotificationCompat.MessagingStyle(Person.Builder().setName("You").build())
        all.takeLast(7).forEach { style.addMessage(it) }
        if (!direct) style.setConversationTitle(room).isGroupConversation = true
        val reply = NotificationCompat.Action.Builder(R.drawable.ic_reply, "Reply", Notices.does(id, "reply", key, words = true)).addRemoteInput(RemoteInput.Builder(Pressed.WORDS).setLabel("Write back").build())
            .setSemanticAction(NotificationCompat.Action.SEMANTIC_ACTION_REPLY).setShowsUserInterface(false).setAllowGeneratedReplies(false).build()
        val n = Notices.make(CHANNEL, room, "", "chat-talk:$key").setStyle(style).setCategory(NotificationCompat.CATEGORY_MESSAGE).setGroup("chat").setSilent(quiet)
            .addAction(reply).addAction(R.drawable.ic_check, "Mark read", Notices.does(id, "read", key))
        if (face != null) n.setLargeIcon(face)
        Notices.show(tag(key), n.build())
    }

    /** Does something with the connection up, though the window may be closed. */
    internal suspend fun <T> awake(does: suspend () -> T): T {
        withTimeoutOrNull(12_000) { up.await() }
        if (!Desk.awake) Lib.ask("rest", "on" to false)
        return try {
            does()
        } finally {
            if (!Desk.awake) Lib.ask("rest", "on" to true)
        }
    }

    override suspend fun noticed(what: String, arg: String, words: String) {
        when (what) {
            "read" -> {
                gone(arg)
                awake { Lib.ask("seen", "key" to arg) }
            }
            "reply" -> if (words.isNotBlank()) try {
                awake { Lib.ask("write", "key" to arg, "text" to words) }
                // it says yours too for a moment, so you see that it went
                val all = told.getOrPut(arg) { mutableListOf() }
                all += NotificationCompat.MessagingStyle.Message(words, System.currentTimeMillis(), null as Person?)
                val c = Desk.all.rows.find { it.key == arg }
                put(arg, c?.direct ?: true, c?.name ?: "", null, all, true)
                delay(1_200)
                gone(arg)
            } catch (e: Trouble) {
                Notices.show(tag(arg), Notices.make(CHANNEL, "Your answer wasn't sent", e.message ?: "", "chat-talk:$arg").build())
            }
        }
        Desk.changed()
    }

    override suspend fun check() {
        withTimeoutOrNull(20_000) { up.await() } ?: return
        // it can't wait for messages if Android stopped it: this starts it again where it may
        if (Desk.push) return Desk.who()
        if (Set.closed == "off" || Desk.accounts.orEmpty().isEmpty()) return
        val now = Fmt.now()
        Lib.ask("since", "at" to Set.heard)
        awake { Lib.ask("caught", "secs" to 45) }
        Set.heard = now
        Desk.lay()
    }

    override suspend fun forget() {
        Waiter.want("chat", "", false)
        Lib.ask("forget")
    }

    // ── the window ──

    override fun full(entry: Entry) = entry.page in setOf("chat-talk", "chat-sign", "chat-video", "chat-key")

    @Composable
    override fun Page(entry: Entry) {
        // what's behind the lock isn't in the app switcher either
        if (Set.lock) DisposableEffect(Unit) {
            Door.shown++
            Window.hidden(true)
            onDispose { if (--Door.shown == 0) Window.hidden(false) }
        }
        if (Set.lock && !Door.open) return Door.Page()
        when (entry.page) {
            "chat" -> Room(entry)
            "chat-talk" -> TalkPage(entry)
            "chat-about" -> AboutPage(entry)
            "chat-person" -> PersonPage(entry)
            "chat-new" -> NewPage(entry)
            "chat-room" -> PreviewPage(entry)
            "chat-inside" -> InsidePage(entry)
            "chat-sign" -> SignPage(entry)
            "chat-account" -> AccountPage(entry)
            "chat-video" -> VideoPage(entry)
            "chat-find" -> FindPage(entry)
            "chat-key" -> KeyPage(entry)
            else -> GivePage(entry)
        }
        Checking(entry)
    }

    @Composable
    override fun Settings() = ChatSettings()

    override fun today(): Waiting? = if (Desk.count == 0) null else Waiting(0) { OnToday() }

    override suspend fun find(words: String): List<Found> {
        if (Set.lock && !Door.open || Desk.accounts.orEmpty().isEmpty()) return emptyList()
        val want = words.trim().lowercase()
        val named = Desk.all.rows.filter { it.name.lowercase().contains(want) }.take(4).map { Found(it.name, if (it.direct) "Conversation" else "Room", icon = R.drawable.ic_message_square, sure = 1.1f) { it.open() } }
        val said = Lib.ask("search", "words" to words, "most" to 5).asList.objs().map { x ->
            Found(x.s("words"), listOf(x.s("who"), x.s("name").takeIf { it != x.s("who") }, x.s("when")).filterNot { it.isNullOrEmpty() }.joinToString(" · "), icon = R.drawable.ic_message_square, sure = 0.7f) {
                Talking.seek = x.s("event")
                Nav.open("chat-talk:${x.s("key")}")
            }
        }
        return named + said
    }

    override fun openSaved(item: JsonObject) = item.s("platform") == "chat" && address(item.s("url"))

    override fun shows(page: String, words: String): Boolean {
        if (page != "Chat") return false
        Nav.tab(id, filters[0].second)
        return true
    }

    /** What the Assistant wrote waits in its conversation, where it can be changed and sent. */
    override suspend fun compose(letter: JsonObject): Boolean {
        if (Set.lock && !Door.open) throw Trouble("Chat is locked on this phone. Open it first.")
        if (Desk.accounts.isNullOrEmpty()) throw Trouble("You aren't signed in to Chat on this phone.")
        // an account goes by another name on the computer, a conversation doesn't
        val room = letter.list("to").objs().firstOrNull()?.s("to")?.substringAfter('|').orEmpty()
        val key = Desk.all.rows.find { it.key.substringAfter('|') == room }?.key
            ?: Lib.ask("goes", "to" to "https://matrix.to/#/$room", "from" to "").takeIf { it.s("kind") == "here" }?.s("key") ?: throw Trouble("That conversation isn't on this phone.")
        main { if (Nav.top.route == "chat-talk:$key") Nav.back() }
        Lib.ask("keep", "key" to key, "text" to letter.s("words"))
        main { Nav.open("chat-talk:$key") }
        return true
    }

    private fun ours(url: String) = url.startsWith("matrix:", true) || url.startsWith("https://matrix.to/#/", true)

    override fun address(url: String): Boolean {
        if (!ours(url) || Desk.accounts.isNullOrEmpty()) return false
        Desk.goes(url)
        return true
    }

    override fun link(intent: Intent): Boolean {
        if (intent.component?.className == "tubcal.chat.Given") {
            Given.it = Given(intent)
            Nav.go("chat")
            Nav.open("chat-give")
            return true
        }
        val u = intent.dataString ?: return false
        if (!ours(u)) return false
        Nav.go("chat")
        Core.scope.launch {
            // it may have been started by this very link
            withTimeoutOrNull(12_000) { up.await() }
            if (Desk.accounts.isNullOrEmpty()) Nav.open("chat-sign") else Desk.goes(u)
        }
        return true
    }

    override fun hush(who: String) {
        if (who != id) Voice.pause()
    }
}

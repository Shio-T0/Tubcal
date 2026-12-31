// The Mail room: your accounts, read and written here. Its Rust half (native/mail) is the
// desktop room's own: the connections, the copy kept on the phone, what a mail says and how
// one is made. It talks to your mail servers itself; nothing goes through anybody else.
package tubcal.mail

import android.content.Intent
import androidx.annotation.Keep
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.core.app.NotificationCompat
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.launch
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import tubcal.R
import tubcal.core.*
import tubcal.ui.Window

@Keep
object Lib : Rust("mail") {
    external override fun open(context: android.content.Context, state: String, cache: String): String
    external override fun call(what: String, body: String): String
}


/** A line of a list: a conversation, a draft kept here, or a mail that waits to go. */
@Serializable
data class Row(
    val kind: String = "conv", val account: String = "", val thread: String = "", val key: String = "", val id: Long = 0, val who: String = "", val address: String = "",
    val initial: String = "", val tint: Int = 0, val count: Int = 0, val subject: String = "", val snippet: String = "", @SerialName("when") val time: String = "", val at: Long = 0,
    val unread: Boolean = false, val starred: Boolean = false, val files: Boolean = false, val answered: Boolean = false,
    /** The account it's in, when there are several, and its colour. */
    val of: String = "", val tone: Int = 0,
    /** A draft another program keeps on the server, alone in its conversation. */
    val draft: Long = 0,
    /** "Today", over the first of a day. */
    val day: String = "", val note: String = "", val bad: Boolean = false,
) {
    val name get() = "$kind $account $thread$key$id"

    fun open() = when {
        kind == "out" -> Nav.open("mail-out:$id")
        kind == "draft" -> Nav.open("mail-write:draft $key")
        draft > 0 -> Nav.open("mail-write:row $draft")
        else -> Nav.open("mail-conv:$account\u001f$thread")
    }
}

@Serializable
data class Got(val rows: List<Row> = emptyList(), val piles: List<Int> = emptyList(), val piled: Boolean = false, val more: Boolean = false, val title: String = "", val first: Boolean = false)

@Serializable
data class Identity(val address: String, val name: String = "")

@Serializable
data class Account(
    val id: String, val kind: String = "", val of: String = "", val address: String = "", val name: String = "", val tint: Int = 0, val on: Boolean = true, val state: String = "", val bad: Boolean = false,
    val signature: String = "", val from: List<Identity> = emptyList(),
)

@Serializable
data class Status(val id: String, val name: String = "", val on: Boolean = true, val busy: String = "", val trouble: String = "", val fine: Long = 0)

@Serializable
data class Place(val key: String, val label: String, val count: Int = 0, val loud: Boolean = false, val depth: Int = 0, val account: String = "", val of: String = "", val open: Boolean = true)

@Serializable
data class Places(val boxes: List<Place> = emptyList(), val folders: List<Place> = emptyList(), val unread: Int = 0)

/** The names are the desktop's own: its code reads them (gather.rs). */
object Set {
    private val c = Choices("mail")

    var keep by c("keep", "3m")
    var pictures by c("pictures", "ask")
    var formatted by c("formatted", true)
    var piles by c("piles", true)
    var read by c("mark_read", true)
    var after by c("after", "list")
    var undo by c("undo_send", 10)
    var quote by c("quote", true)
    var plain by c("plain_default", false)
    var drafts by c("drafts_on_server", true)
    var notify by c("notify", "people")
    var words by c("notify_words", true)
    var size by c("text_size", 1)

    /** While Tubcal is closed: "push" keeps the connection open, "15" looks every quarter of an hour, "off" doesn't. */
    var closed by c("closed", "15")

    /** A conversation pushed aside in a list: archived one way, the bin the other. */
    var swipe by c("swipe", false)

    /** The account you look at alone; empty is all of them. */
    var only by c("only", "")

    val all: JsonObject
        get() = of(
            "keep" to keep, "check" to "push", "pictures" to pictures, "formatted" to formatted, "piles" to piles, "mark_read" to read, "after" to after, "undo_send" to undo, "quote" to quote,
            "plain_default" to plain, "drafts_on_server" to drafts, "notify" to notify, "notify_words" to words, "text_size" to size,
        )

    /** How large a mail's words are drawn. */
    val scale get() = when (size) { 0 -> 0.92f; 2 -> 1.16f; else -> 1.02f }
}

/** The room as it stands. */
object Desk {
    var accounts by mutableStateOf<List<Account>?>(null)
        private set
    var states by mutableStateOf<List<Status>>(emptyList())
        private set
    var places by mutableStateOf(Places())
        private set

    /** The box you're in: "inbox", "sent", "folder:…". */
    var box by mutableStateOf("inbox")
        private set

    /** Goes up when mail came, went or changed: a page reads itself again. */
    var turn by mutableIntStateOf(0)
        private set

    /** Unread mail from people, for Today and the bar. */
    var unread by mutableIntStateOf(0)
        private set
    var waiting by mutableStateOf<List<Row>>(emptyList())
        private set

    /** The conversations picked in a list. */
    val picked = mutableStateMapOf<String, Row>()

    /** The list a conversation was opened from, for the next one after it's archived. */
    var among: List<Row> = emptyList()

    val on get() = accounts.orEmpty().filter { it.on }
    val only get() = Set.only.takeIf { o -> on.size > 1 && on.any { it.id == o } } ?: ""

    /** "Getting mail", said while it does. */
    val busy get() = states.firstOrNull { it.on && it.busy.isNotEmpty() && (only.isEmpty() || it.id == only) }?.busy ?: ""
    val troubled get() = states.filter { it.on && it.trouble.isNotEmpty() && (only.isEmpty() || it.id == only) }

    fun to(key: String) {
        picked.clear()
        box = key
        changed()
    }

    fun alone(id: String) {
        Set.only = id
        // its folders aren't the other's
        to(if (box.startsWith("folder:") && id.isNotEmpty() && !box.startsWith("folder:$id\u001f")) "inbox" else box)
    }

    suspend fun who() {
        val a = Lib.ask("accounts").to<List<Account>>()
        val s = Lib.ask("state").to<List<Status>>()
        main {
            accounts = a
            states = s
            Waiter.want("mail", "new mail", Set.closed == "push" && a.any { it.on })
        }
    }

    suspend fun lay() {
        val p = Lib.ask("boxes", "account" to only).to<Places>()
        val w = Lib.ask("waiting", "most" to 4)
        val rows = w.list("rows").to<List<Row>>()
        main {
            places = p
            unread = w.int("count")
            waiting = rows
        }
    }

    private var soon: Job? = null

    /** Many things change at once when mail comes in: they're looked at together. */
    fun changed() = Core.ui {
        if (soon?.isActive == true) return@ui
        soon = Core.scope.launch {
            delay(120)
            turn++
            lay()
        }
    }

    fun look(): Unit = Core.scope.launch {
        val folder = if (box.startsWith("folder:")) box.substringAfter('\u001f') else ""
        val account = if (folder.isNotEmpty()) box.removePrefix("folder:").substringBefore('\u001f') else only
        Lib.ask("look", "account" to account, "folder" to folder)
    }.let {}

    // ── what's done to mail ──

    /** Something done to some conversations, with a way back where there is one. */
    fun act(what: String, rows: List<Row>, to: String = "", query: String = "", then: () -> Unit = {}): Unit = Core.scope.launch {
        val list = rows.filter { it.kind == "conv" }.map { of("account" to it.account, "thread" to it.thread) }
        if (list.isEmpty()) return@launch
        val v = Lib.ask("act", "do" to what, "to" to to, "box" to box, "query" to query, "list" to list)
        picked.clear()
        changed()
        then()
        val moves = v.list("moves")
        when {
            moves.isNotEmpty() -> Say.offer(v.s("said"), "Undo") { Core.scope.launch { Lib.ask("undo", "moves" to moves); changed() } }
            what == "snooze" && v.int("until") > 0 -> Say.offer(v.s("said"), "Undo") { act("snooze", rows, "0") }
            what == "star" || what == "read" || what == "unread" -> if (rows.size > 1) Say.it(v.s("said"))
            else -> Say.it(v.s("said"))
        }
    }.let {}

    /** Writes a new mail: to nobody yet, or to an address (a whole `mailto:` too). */
    fun write(to: String = "") {
        if (on.isEmpty() && accounts != null) return Nav.open("settings:mail")
        Nav.open("mail-write:new $to")
    }
}

object Mail : Module {
    override val id = "mail"
    override val pages = setOf("mail", "mail-conv", "mail-out", "mail-write", "mail-find", "mail-source", "mail-account")
    override val note get() = if (Desk.unread > 0) "${Desk.unread.coerceAtMost(99)}" else ""

    private const val CHANNEL = "mail"

    override suspend fun start() {
        Notices.channel(CHANNEL, "New mail")
        Lib.ask("choices", "all" to Set.all)
        Lib.on(Core.scope) { heard(it) }
        bridge()
        Desk.who()
        Desk.lay()
        main { follow() }
    }

    /** Proton Mail Bridge runs on the computer. Where the linked one's is met on this phone. */
    suspend fun bridge(): Boolean {
        val at = Modules.all.firstNotNullOfOrNull { it.doors() } ?: return false
        Lib.ask("doors", "doors" to at)
        return true
    }

    override fun reached() {
        val there = Desk.on.filter { it.kind == "proton" }.ifEmpty { return }
        Core.scope.launch {
            bridge()
            for (a in there) Lib.ask("look", "account" to a.id)
        }
    }

    /** The connections go while Tubcal is in front, or always when mail should come straight away. */
    private fun follow() {
        Core.scope.launch {
            snapshotFlow { Set.all }.collectLatest {
                Lib.ask("choices", "all" to it)
                Desk.changed()
            }
        }
        Core.scope.launch {
            snapshotFlow { (Core.shown || Set.closed == "push") to Core.shown }.collectLatest { (up, shown) ->
                if (up) Lib.ask("awake", "on" to true)
                // what waits to go still goes with the window closed
                Background.once("mail", if (shown) null else Lib.ask("next").text().toLongOrNull())
                if (!up) {
                    delay(15_000)
                    Lib.ask("awake", "on" to false)
                }
            }
        }
        Core.scope.launch { snapshotFlow { Set.closed }.collectLatest { Desk.who() } }
        Core.scope.launch {
            while (true) {
                delay(60_000)
                if (Core.shown || Set.closed == "push") Lib.ask("minute").text().toIntOrNull()?.takeIf { it > 0 }?.let { Desk.changed() }
            }
        }
    }

    private suspend fun heard(e: JsonObject) {
        when (e.s("what")) {
            "changed" -> Desk.changed()
            "state" -> Desk.who()
            "fresh" -> tell(e.at("ids"))
            "sent" -> {
                Desk.changed()
                if (e.b("ok")) {
                    if (Core.shown && !e.b("told")) Say.it(if (e.s("words").isEmpty()) "Sent" else "Sent: ${e.s("words")}")
                } else if (Core.shown) Say.bad(e.s("words"))
                else Notices.show("mail:out", Notices.make(CHANNEL, "Mail not sent", e.s("words"), "mail-out:${e.s("out")}").build())
            }
            "web" -> Core.scope.launch { Signing.page(e.s("url")) }
        }
    }

    /** Notices of new mail, one for each conversation. None while you're in the room. */
    private suspend fun tell(ids: JsonElement) {
        if (Core.shown && Nav.room == id) return
        val new = Lib.ask("fresh", "ids" to ids).asList.objs()
        if (new.isEmpty() || !Notices.allowed) return
        for (m in new.takeLast(8)) {
            val where = "${m.s("account")}\u001f${m.s("thread")}"
            val n = Notices.make(CHANNEL, if (Set.words) m.s("who") else "New mail", if (Set.words) m.s("subject") else "", "mail-conv:$where").setGroup("mail").setCategory(NotificationCompat.CATEGORY_EMAIL)
                .addAction(R.drawable.ic_archive, "Archive", Notices.does(id, "archive", where)).addAction(R.drawable.ic_mail_open, "Mark as read", Notices.does(id, "read", where))
            if (Set.words && m.s("snippet").isNotEmpty()) n.setStyle(NotificationCompat.BigTextStyle().bigText("${m.s("subject")}\n${m.s("snippet")}"))
            if (m.has("at")) n.setWhen(m.i("at")!! * 1000).setShowWhen(true)
            Notices.show("mail:$where", n.build())
        }
        Notices.show(
            "mail", Notices.make(CHANNEL, "Mail", Fmt.many(Desk.unread.coerceAtLeast(new.size), "unread mail"), "mail").setGroup("mail").setGroupSummary(true)
                .setGroupAlertBehavior(NotificationCompat.GROUP_ALERT_CHILDREN).build(),
        )
    }

    override suspend fun noticed(what: String, arg: String, words: String) {
        Lib.ask("act", "do" to what, "to" to "", "box" to "inbox", "query" to "", "list" to listOf(of("account" to arg.substringBefore('\u001f'), "thread" to arg.substringAfter('\u001f'))))
        Notices.gone("mail:$arg")
        // with the window closed nobody else carries it to the server
        if (!Core.shown && Set.closed != "push") Lib.ask("check")
        Desk.changed()
    }

    override suspend fun check() {
        Lib.ask("minute")
        // it can't wait for mail if Android stopped it: this starts it again where it may
        if (Set.closed == "push") Desk.who()
        val next = if (Set.closed == "off") Lib.ask("next").text() else Lib.ask("check").s("next")
        if (Set.closed == "off" && (next.toLongOrNull() ?: Long.MAX_VALUE) <= Fmt.now()) Lib.ask("check")
        next.toLongOrNull()?.takeIf { it > Fmt.now() }?.let { Background.once("mail", it) }
        Desk.lay()
    }

    override suspend fun forget() {
        Waiter.want("mail", "", false)
        Background.once("mail", null)
    }

    override fun full(entry: Entry) = entry.page in setOf("mail-write", "mail-account")

    @Composable
    override fun Page(entry: Entry) = when (entry.page) {
        "mail" -> Room(entry)
        "mail-find" -> FindMail(entry)
        "mail-conv" -> Conversation(entry)
        "mail-out" -> Outgoing(entry)
        "mail-write" -> Composer(entry)
        "mail-source" -> Source(entry)
        else -> AccountPage(entry)
    }

    @Composable
    override fun Settings() = MailSettings()

    override fun today(): Waiting? = if (Desk.unread == 0 || Desk.waiting.isEmpty()) null else Waiting(0) { OnToday() }

    override suspend fun find(words: String): List<Found> = Lib.ask("find", "words" to words, "most" to 6).to<List<Row>>().map { r ->
        Found(r.subject, listOf(r.who, r.time).joinToString(" · "), icon = R.drawable.ic_mail, sure = 0.8f) { r.open() }
    }

    override fun openSaved(item: JsonObject): Boolean {
        if (item.s("platform") != "mail") return false
        Core.scope.launch {
            val at = Lib.ask("place", "ids" to item.obj("extra").list("ids"))
            if (at !is JsonObject) Say.it("This mail isn't on this phone.") else Nav.open("mail-conv:${at.s("account")}\u001f${at.s("thread")}")
        }
        return true
    }

    override fun shows(page: String, words: String): Boolean {
        val box = mapOf("Inbox" to "inbox", "Starred mail" to "starred", "Snoozed mail" to "snoozed", "Drafts" to "drafts", "Sent mail" to "sent", "Outbox" to "outbox", "Mail archive" to "archive", "Spam" to "junk", "Bin" to "trash")[page]
            ?: Desk.places.folders.find { it.label.equals(page.substringBefore(" (").trim(), true) || it.label.equals(page, true) }?.key
        when {
            page == "New email" -> Desk.write()
            box == null -> return false
            else -> {
                Desk.to(box)
                Nav.tab(id, "")
            }
        }
        return true
    }

    override val letters = object : Letters {
        override val addresses get() = Desk.accounts.orEmpty().filter { it.on }.flatMap { a -> a.from.map { it.address } }.filter { it.isNotEmpty() }
        override suspend fun send(letter: JsonObject) {
            Lib.ask("date", *letter.entries.map { it.key to it.value }.toTypedArray())
        }
    }

    override suspend fun compose(letter: JsonObject): Boolean {
        if (Desk.on.isEmpty()) throw Trouble("There's no mail account on this phone yet.")
        val l = letter.with("answers" to letter.obj("answers").obj("extra").list("ids"))
        main {
            Composing.asked = l
            Nav.open("mail-write:asked ${Fmt.now()}")
        }
        return true
    }

    override fun link(intent: Intent): Boolean {
        if (intent.component?.className == "tubcal.mail.Given") {
            Composing.given = Given(intent)
            Desk.write()
            return true
        }
        val u = intent.data ?: return false
        if (u.scheme?.lowercase() != "mailto") return false
        Desk.write(intent.dataString ?: "")
        return true
    }

    override fun address(url: String): Boolean {
        if (!url.startsWith("mailto:", true)) return false
        Desk.write(url)
        return true
    }
}

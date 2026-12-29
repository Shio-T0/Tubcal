package tubcal.mail

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonObject
import tubcal.R
import tubcal.core.*
import tubcal.core.Entry
import tubcal.ui.*
import tubcal.ui.Trouble

// ── Settings → Mail ─────────────────────────────────────────────────────────

@Composable
internal fun MailSettings() {
    val accounts = Desk.accounts.orEmpty()
    var adding by remember { mutableStateOf(false) }
    if (accounts.isEmpty()) AddAccount()
    else Group("Accounts") {
        accounts.forEach { a ->
            Row(Modifier.fillMaxWidth().press { Nav.open("mail-account:${a.id}") }.padding(horizontal = 18.dp, vertical = 12.dp).dim(!a.on, 0.55f), Arrangement.spacedBy(14.dp), Alignment.CenterVertically) {
                Mark(a.name.take(1).uppercase(), a.tint, 36.dp)
                Column(Modifier.weight(1f), Arrangement.spacedBy(1.dp)) {
                    Text(a.name, style = Type.body, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Text(if (a.on) a.state else "Turned off", color = if (a.bad && a.on) ink.shu else ink.ink3, style = Type.small, maxLines = 2, overflow = TextOverflow.Ellipsis)
                }
                Glyph(R.drawable.ic_chevron_right, 16.dp, ink.ink4)
            }
        }
        Setting("Add an account", icon = R.drawable.ic_plus, does = { adding = true })
    }
    Group("New mail") {
        Choose(
            "Check while Tubcal is closed", about = "“Instantly” keeps a connection open, which uses some battery and shows a silent notification. While Tubcal is open, new mail always arrives instantly.",
            options = listOf("push" to "Instantly", "15" to "Every 15 minutes", "off" to "Never"), on = Set.closed,
        ) { v -> if (v == "off") Set.closed = v else Window.notices { Set.closed = v } }
        Choose("Notifications", options = listOf("people" to "Mail from people", "all" to "All mail", "none" to "Nothing"), on = Set.notify) { v -> if (v == "none") Set.notify = v else Window.notices { Set.notify = v } }
        Switch("Show sender and subject", value = Set.words, active = Set.notify != "none", about = "When this is off, notifications only say that there's new mail.") { Set.words = it }
    }
    Group("Reading") {
        Choose("Text size", options = listOf(0 to "Small", 1 to "Normal", 2 to "Large"), on = Set.size) { Set.size = it }
        Switch("Split the inbox", value = Set.piles, about = "Sorts mail into People, Newsletters and Notifications by its headers. You can move a sender to another group.") { Set.piles = it }
        Choose("Remote pictures", "Loading one tells the sender when you opened the mail, and roughly where you are.", listOf("ask" to "Blocked", "always" to "Shown"), Set.pictures) { Set.pictures = it }
        Switch("Original layout", value = Set.formatted, about = "Keeps headings, lists and pictures in place. When this is off, you see the plain text version if the mail has one.") { Set.formatted = it }
        Switch("Mark as read when opened", value = Set.read) { Set.read = it }
        Choose("After archiving or deleting", options = listOf("list" to "Back to the list", "next" to "Open the next mail"), on = Set.after) { Set.after = it }
        Switch("Swipe actions", "Right to archive, left to delete", Set.swipe) { Set.swipe = it }
    }
    Group("Writing") {
        Choose("Undo send", options = listOf(0 to "Off", 5 to "5 seconds", 10 to "10 seconds", 20 to "20 seconds", 30 to "30 seconds"), on = Set.undo) { Set.undo = it }
        Switch("Quote when replying", value = Set.quote) { Set.quote = it }
        Switch("Plain text by default", value = Set.plain) { Set.plain = it }
        Switch("Save drafts to the server", value = Set.drafts, about = "So you can finish them on another device.") { Set.drafts = it }
    }
    Group("Storage") {
        Choose("Mail on this phone", "", listOf("3m" to "Last 3 months", "1y" to "Last year", "all" to "All mail", "open" to "Only mail I open"), Set.keep, "Only mail on this phone can be searched or read offline. The rest stays on the server.") { Set.keep = it }
        var copy by remember { mutableStateOf<JsonObject?>(null) }
        var sure by remember { mutableStateOf(false) }
        LaunchedEffect(Desk.turn) { copy = Lib.ask("copy").asObj }
        val c = copy
        if (c != null && c.int("mails") > 0) Setting("Delete the local copy", "${Fmt.many(c.int("mails"), "mail")}, ${c.s("size")}", does = { sure = true })
        if (sure) Sure("Delete the local copy?", "Your mail stays on the server and is downloaded again. Drafts and unsent mail are kept.", "Delete", { sure = false }) {
            Core.scope.launch {
                Lib.ask("forget")
                Desk.changed()
                Say.it("Deleted. Downloading your mail again.")
            }
        }
    }
    if (adding) Sheet({ adding = false }) { close ->
        SheetTitle("Choose an account type")
        kinds.forEach { (k, n, w, i) -> Line(n, i, w) { close { Nav.open("mail-account:new $k") } } }
    }
}

private data class KindOf(val key: String, val name: String, val words: String, val icon: Int)

private val kinds = listOf(
    KindOf("gmail", "Gmail", "With an app password", R.drawable.ic_mail),
    KindOf("outlook", "Outlook or Hotmail", "With a Microsoft sign-in", R.drawable.ic_mail),
    KindOf("proton", "Proton Mail", "Through Proton Mail Bridge on your computer", R.drawable.ic_lock),
    KindOf("imap", "Other account", "Any IMAP provider, such as Fastmail, iCloud or GMX", R.drawable.ic_at_sign),
)

@Composable
internal fun AddAccount() = Group("Add an account") {
    kinds.forEach { k -> Setting(k.name, k.words, k.icon, does = { Nav.open("mail-account:new ${k.key}") }) { Glyph(R.drawable.ic_chevron_right, 16.dp, ink.ink4) } }
}

// ── one account ─────────────────────────────────────────────────────────────

@Serializable
private data class Form(
    val id: String = "", val kind: String = "imap", val address: String = "", val name: String = "", val label: String = "", val login: String = "", val imap_host: String = "", val imap_port: String = "993",
    val imap_sec: String = "tls", val smtp_host: String = "", val smtp_port: String = "465", val smtp_sec: String = "tls", val save_sent: Boolean = true, val signature: String = "", val aliases: String = "",
    val client_id: String = "", val note: String = "", val has_password: Boolean = false, val signed_in: Boolean = false,
)

/** The form of an account, as it's filled in. */
@Stable
private class Filling(val arg: String, val scope: CoroutineScope) {
    var f by mutableStateOf<Form?>(null)
    var password by mutableStateOf("")
    var servers by mutableStateOf(false)
    var busy by mutableStateOf("")
    var good by mutableStateOf("")
    var bad by mutableStateOf("")

    /** A certificate that isn't one to trust by itself: Bridge's own. */
    var print by mutableStateOf("" to "")
    val new = arg.startsWith("new ")

    /** What was there when it was opened or last saved. */
    var was by mutableStateOf<Form?>(null)

    /** Bridge can't be reached: this phone isn't linked to a computer. */
    var alone by mutableStateOf(false)

    init {
        scope.launch {
            load()
            alone = f?.kind == "proton" && !Mail.bridge()
        }
    }

    suspend fun load(id: String = arg) {
        val v = if (id.startsWith("new ")) Lib.ask("form", "kind" to id.removePrefix("new ")) else Lib.ask("form", "id" to id)
        f = v.to()
        was = f
    }

    fun body() = arrayOf<Pair<String, Any?>>("form" to Loose.encodeToJsonElement(Form.serializer(), f!!), "password" to password)

    /** The servers follow the address, while nobody changed them by hand. */
    suspend fun follow() {
        val now = f ?: return
        if (!new || now.id.isNotEmpty() || now.kind != "imap" && was?.kind != "imap" || '@' !in now.address) return
        val n = Lib.ask("form", "kind" to "imap", "address" to now.address.trim()).to<Form>()
        f = now.copy(
            kind = n.kind, note = n.note, imap_host = n.imap_host, imap_port = n.imap_port, imap_sec = n.imap_sec, smtp_host = n.smtp_host, smtp_port = n.smtp_port, smtp_sec = n.smtp_sec, save_sent = n.save_sent,
        )
    }

    fun words() {
        good = ""
        bad = ""
        print = "" to ""
    }

    /** Signs in with what's there. True when it worked. */
    suspend fun check(): Boolean {
        words()
        busy = "check"
        try {
            if (f?.kind == "proton") Mail.bridge()
            val v = Lib.ask("test", *body())
            if (v.b("ok")) good = v.s("words") else {
                bad = v.s("words")
                print = v.s("fingerprint") to v.s("shown")
            }
            return v.b("ok")
        } catch (e: tubcal.core.Trouble) {
            bad = e.message ?: ""
            return false
        } finally {
            busy = ""
        }
    }

    suspend fun save(): JsonObject? = try {
        busy = "save"
        val v = Lib.ask("save", *body()).asObj
        password = ""
        Desk.who()
        Desk.changed()
        load(v.s("id"))
        v
    } catch (e: tubcal.core.Trouble) {
        bad = e.message ?: ""
        null
    } finally {
        busy = ""
    }
}

/** Whether Microsoft's page is open in the browser meanwhile. */
internal object Signing {
    var on by mutableStateOf("")

    fun start(id: String, done: suspend (String?) -> Unit): Unit = Core.scope.launch {
        on = id
        try {
            Lib.ask("signin", "id" to id)
            on = ""
            done(null)
        } catch (e: tubcal.core.Trouble) {
            on = ""
            done(e.message)
        } finally {
            on = ""
        }
    }.let {}

    /** The page to sign in on: Tubcal stays awake for the browser's answer. */
    suspend fun page(url: String) {
        val id = on
        if (id.isEmpty()) return Window.web(url)
        SigningIn.wait("Microsoft", url, "mail-account:$id") { on.isEmpty() }
    }
}

@Composable
fun AccountPage(e: Entry) {
    val w = e.keep("form") { Filling(e.arg, it) }
    val f = w.f
    val scope = rememberCoroutineScope()
    val fresh = w.new && f?.id.isNullOrEmpty()
    var remove by remember { mutableStateOf(false) }
    Column(Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal + WindowInsetsSides.Bottom))) {
        TopBar(if (fresh) "" else f?.address ?: "")
        if (f == null) return@Column
        val kind = kinds.find { it.key == f.kind } ?: kinds.last()
        fun set(n: Form) {
            w.f = n
            w.words()
        }
        Column(Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(horizontal = Gap.edge).padding(top = 14.dp), Arrangement.spacedBy(18.dp)) {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Title(if (fresh) (if (f.kind == "imap") "Mail account" else kind.name) else f.label.ifEmpty { f.address }, Type.name)
                if (f.note.isNotEmpty() && f.kind != "imap") Text(f.note, color = ink.ink2, style = Type.small)
                if (w.alone) Slip(Modifier.fillMaxWidth()) {
                    Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                        Text("Bridge runs on your computer", style = Type.strong)
                        Text(if (Modules.has("computer")) "Link this phone to your computer, then turn on “Proton Mail Bridge” there in Settings → Phone." else "You need the Computer module to connect to it.", color = ink.ink2, style = Type.small)
                        Row { Button(if (Modules.has("computer")) "Link to the computer" else "Add the module", small = true) { Nav.open(if (Modules.has("computer")) "computer" else "modules") } }
                    }
                }
                if (fresh && f.kind == "gmail") Row { Button("Create an app password", icon = R.drawable.ic_external_link, kind = Kind.Line, small = true) { Window.web("https://myaccount.google.com/apppasswords") } }
            }
            LaunchedEffect(f.address) {
                delay(350)
                w.follow()
            }
            Field(f.address, { set(f.copy(address = it.trim())) }, hint = "you@example.org", label = "Address", type = KeyboardType.Email, open = fresh)
            if (f.kind != "outlook") Field(
                w.password, { w.password = it; w.words() }, label = when (f.kind) { "gmail" -> "App password"; "proton" -> "Bridge password"; else -> "Password" },
                hint = if (f.has_password) "Saved. Type a new one to change it." else "", secret = true,
            ) else Microsoft(w, f, { set(it) })
            // it comes as the address is typed: above the fields it would push them away from under your thumb
            if (f.note.isNotEmpty() && f.kind == "imap") Text(f.note, Modifier.padding(horizontal = 4.dp).offset(y = (-8).dp), ink.ink3, style = Type.small)
            Field(f.name, { set(f.copy(name = it)) }, hint = "Shown on mail you send", label = "Your name")

            if (f.kind == "imap" || f.kind == "proton") {
                val unknown = f.address.contains('@') && f.imap_host.isEmpty()
                val open = w.servers || unknown
                Setting("Servers", if (unknown) "Unknown provider. Look up its IMAP and SMTP servers in its help pages." else "${f.imap_host.ifEmpty { "Set from your address" }}${if (f.smtp_host.isNotEmpty() && f.smtp_host != f.imap_host) " and ${f.smtp_host}" else ""}", does = { w.servers = !w.servers }) {
                    Glyph(if (open) R.drawable.ic_chevron_up else R.drawable.ic_chevron_down, 16.dp, ink.ink3)
                }
                if (open) {
                    ServerFields("Incoming (IMAP)", f.imap_host, f.imap_port, f.imap_sec) { h, p, s -> set(f.copy(imap_host = h, imap_port = p, imap_sec = s)) }
                    ServerFields("Outgoing (SMTP)", f.smtp_host, f.smtp_port, f.smtp_sec) { h, p, s -> set(f.copy(smtp_host = h, smtp_port = p, smtp_sec = s)) }
                    Field(f.login, { set(f.copy(login = it.trim())) }, hint = f.address, label = "Username, if it isn't your address")
                    if (f.kind == "imap") Inset { Switch("Save sent mail to Sent", value = f.save_sent, about = "Turn this off if sent mail shows up twice. Some servers save a copy themselves.") { set(f.copy(save_sent = it)) } }
                }
            }
            if (!fresh) {
                Field(f.signature, { set(f.copy(signature = it)) }, hint = "Added below your mail", label = "Signature", lines = 3)
                if (f.kind != "outlook") Field(f.aliases, { set(f.copy(aliases = it)) }, hint = "other@example.org, Name <third@example.org>", label = "Other addresses you send from")
                Field(f.label, { set(f.copy(label = it)) }, hint = f.address, label = "Account name")
            }
            Outcome(w, fresh)
            Do(w, f, fresh)
            if (!fresh) {
                val on = Desk.accounts.orEmpty().find { it.id == f.id }?.on != false
                Inset {
                    Switch("Account on", value = on, about = "When this is off, its mail stays on this phone but new mail isn't checked.") { v -> scope.launch { Lib.ask("on", "id" to f.id, "on" to v); Desk.who(); Desk.changed() } }
                    if (Desk.accounts.orEmpty().size > 1) Setting("Order") {
                        RoundButton(R.drawable.ic_chevron_up, "Move up") { scope.launch { Lib.ask("move", "id" to f.id, "by" to -1); Desk.who() } }
                        RoundButton(R.drawable.ic_chevron_down, "Move down") { scope.launch { Lib.ask("move", "id" to f.id, "by" to 1); Desk.who() } }
                    }
                }
                Button("Remove account", Modifier.fillMaxWidth(), R.drawable.ic_log_out, Kind.Danger) { remove = true }
            }
            Spacer(Modifier.height(20.dp))
        }
    }
    if (remove && f != null) Sure("Remove ${f.address}?", "This deletes its sign-in and its mail from this phone. The mail stays on the server.", "Remove", { remove = false }) {
        Core.scope.launch {
            Lib.ask("remove", "id" to f.id)
            Desk.who()
            if (Desk.accounts.orEmpty().none { it.id == Set.only }) Set.only = ""
            Desk.to("inbox")
            Say.it("Account removed")
        }
        Nav.back()
    }
}

/** A group inside a page that has its own margins. */
@Composable
private fun Inset(content: @Composable ColumnScope.() -> Unit) = Column(Modifier.fillMaxWidth().background(ink.panel, RoundedCornerShape(Round.l)).padding(vertical = 4.dp), content = content)

/** The one button that matters now, and the quieter ones beside it. */
private suspend fun keep(w: Filling, fresh: Boolean) {
    val v = w.save() ?: return
    if (fresh && !v.b("sign_in")) {
        // new mail is worth telling about; Android asks once
        if (Set.notify != "none") Window.notices {}
        Desk.to("inbox")
        Nav.back()
        Nav.go("mail")
    } else if (!fresh) Say.it("Saved")
}

@Composable
private fun Do(w: Filling, f: Form, fresh: Boolean) {
    val scope = rememberCoroutineScope()
    val keys = LocalSoftwareKeyboardController.current
    suspend fun keep() = keep(w, fresh)
    if (fresh) {
        if (f.kind == "outlook") Button("Continue", Modifier.fillMaxWidth(), on = f.address.isNotBlank() && f.client_id.isNotBlank(), busy = w.busy.isNotEmpty()) { scope.launch { keep() } }
        else {
            Button("Sign in", Modifier.fillMaxWidth(), on = f.address.isNotBlank() && w.password.isNotEmpty() && f.imap_host.isNotEmpty(), busy = w.busy.isNotEmpty()) {
                // what the servers say comes under the fields
                keys?.hide()
                scope.launch { if (w.check()) keep() }
            }
            // the server may only be away for now
            if (w.bad.isNotEmpty() && w.print.first.isEmpty()) Button("Save anyway", Modifier.fillMaxWidth(), kind = Kind.Quiet) { scope.launch { keep() } }
        }
    } else Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        Button("Save", Modifier.weight(1f), on = f != w.was || w.password.isNotEmpty(), busy = w.busy == "save") { scope.launch { keep() } }
        Button("Test", Modifier.weight(1f), kind = Kind.Line, busy = w.busy == "check") { scope.launch { w.check() } }
    }
}

@Composable
private fun ServerFields(name: String, host: String, port: String, sec: String, set: (String, String, String) -> Unit) = Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.Bottom) {
        Field(host, { set(it.trim(), port, sec) }, Modifier.weight(1f), "mail.example.org", name, type = KeyboardType.Uri)
        Field(port, { p -> set(host, p.filter { it.isDigit() }.take(5), sec) }, Modifier.width(84.dp), label = "Port", type = KeyboardType.Number)
    }
    Pick(listOf("tls" to "TLS", "starttls" to "STARTTLS"), sec) { set(host, port, it) }
}

/** Microsoft lets an app read mail only through a registration of one's own. */
@Composable
private fun Microsoft(w: Filling, f: Form, set: (Form) -> Unit) {
    val scope = rememberCoroutineScope()
    Step(1, "Register an app", "At entra.microsoft.com, preferably on a computer: App registrations → New registration, with any name and personal Microsoft accounts allowed. Then Authentication → Add a platform → Mobile and desktop applications, with the address http://localhost. It's free, and Tubcal on your computer can use the same one.") {
        Button("Open the page", icon = R.drawable.ic_external_link, kind = Kind.Line, small = true) { Window.web("https://entra.microsoft.com/#view/Microsoft_AAD_RegisteredApps/ApplicationsListBlade") }
    }
    Step(2, "Application (client) ID", "On the app's Overview page") { Field(f.client_id, { set(f.copy(client_id = it.trim())) }, Modifier.fillMaxWidth(), "00000000-0000-0000-0000-000000000000") }
    Step(3, if (f.signed_in) "Signed in" else "Sign in", if (f.signed_in) "Tubcal never sees your password." else "Opens in your browser.") {
        if (f.id.isNotEmpty()) Button(if (f.signed_in) "Sign in again" else "Sign in with Microsoft", kind = if (f.signed_in) Kind.Line else Kind.Paper, small = true, caps = false, busy = Signing.on == f.id) {
            Signing.start(f.id) { trouble ->
                if (trouble != null) w.bad = trouble else {
                    w.load(f.id)
                    w.good = "Signed in. Downloading your mail."
                    Desk.who()
                    Desk.look()
                }
            }
        }
    }
    LaunchedEffect(f.id) { if (f.id.isNotEmpty()) scope.launch { Desk.who() } }
}

@Composable
private fun Step(n: Int, title: String, words: String, content: @Composable () -> Unit) = Row(horizontalArrangement = Arrangement.spacedBy(14.dp)) {
    Text("$n", Modifier.width(18.dp), ink.ink3, style = Type.h3)
    Column(Modifier.weight(1f), Arrangement.spacedBy(8.dp)) {
        Text(title, style = Type.strong)
        Text(words, color = ink.ink3, style = Type.small)
        content()
    }
}

/** What the last try found. */
@Composable
private fun Outcome(w: Filling, fresh: Boolean) {
    if (w.busy == "check") return Row(horizontalArrangement = Arrangement.spacedBy(11.dp), verticalAlignment = Alignment.CenterVertically) {
        Turning(16.dp)
        Text("Testing the connection", color = ink.ink2, style = Type.small)
    }
    if (w.good.isNotEmpty()) Row(horizontalArrangement = Arrangement.spacedBy(11.dp), verticalAlignment = Alignment.CenterVertically) {
        Glyph(R.drawable.ic_check, 17.dp, ink.moss)
        Text(w.good, color = ink.ink2, style = Type.small)
    }
    if (w.bad.isEmpty()) return
    Column(Modifier.fillMaxWidth().background(ink.shuSoft, RoundedCornerShape(Round.m)).padding(14.dp), Arrangement.spacedBy(10.dp)) {
        Row(horizontalArrangement = Arrangement.spacedBy(11.dp)) {
            Glyph(R.drawable.ic_triangle_alert, 17.dp, ink.shu)
            Text(w.bad, style = Type.small)
        }
        if (w.print.first.isNotEmpty()) {
            Text("Certificate fingerprint. Compare it with the one Bridge exports in its advanced settings:", color = ink.ink2, style = Type.small)
            SelectionContainer { Text(w.print.second.split(':').chunked(8).joinToString("\n") { it.joinToString(":") }, style = Type.tiny.copy(fontFamily = tubcal.ui.Face.mono, fontWeight = FontWeight.W500)) }
            Row {
                Button("Trust this certificate", icon = R.drawable.ic_lock, kind = Kind.Line, small = true) {
                    // the page's scope: this box goes away as soon as the check begins
                    w.scope.launch {
                        Lib.ask("trust", *w.body(), "fingerprint" to w.print.first)
                        if (w.check() && fresh) keep(w, true)
                    }
                }
            }
        }
    }
}

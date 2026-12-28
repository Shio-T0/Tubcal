package tubcal.chat

import android.net.Uri
import androidx.activity.compose.BackHandler
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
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
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import tubcal.R
import tubcal.core.*
import tubcal.core.Entry
import tubcal.ui.*

/** Signing in: which server, and then its own way of letting you in. */
internal object Joining {
    var step by mutableStateOf("server")
    var typed by mutableStateOf("")
    var user by mutableStateOf("")
    var password by mutableStateOf("")
    var home by mutableStateOf("")
        private set
    var byBrowser by mutableStateOf(false)
        private set
    var byPassword by mutableStateOf(false)
        private set
    var busy by mutableStateOf(false)
        private set
    var trouble by mutableStateOf("")
        private set

    fun fresh(address: String) {
        step = "server"
        typed = address
        user = ""
        password = ""
        trouble = ""
    }

    private fun go(does: suspend () -> Unit) {
        if (busy) return
        busy = true
        trouble = ""
        Core.scope.launch {
            try {
                does()
            } catch (e: Trouble) {
                trouble = e.message ?: ""
            } finally {
                busy = false
            }
        }
    }

    fun look() = go {
        val v = Lib.ask("look", "typed" to typed.trim())
        home = v.s("home")
        byBrowser = v.b("browser")
        byPassword = v.b("password")
        // "@anna:example.org" says the name already
        if (typed.trim().startsWith("@")) user = typed.trim().drop(1).substringBefore(':')
        step = "doors"
    }

    fun enter() = go {
        val id = Lib.ask("password", "user" to user.trim(), "password" to password).text()
        password = ""
        come(id)
    }

    fun browser() = go {
        step = "browser"
        try {
            come(Lib.ask("browser").text())
        } catch (e: Trouble) {
            // you went back yourself: that needs no words
            if (step != "browser") return@go
            step = "doors"
            throw e
        }
    }

    /** The page to sign in on: Tubcal stays awake for the browser's answer. */
    suspend fun page(url: String) {
        SigningIn.wait(home.ifEmpty { "Matrix" }, url, if (Nav.top.page == "chat-sign") "chat-sign" else "chat") { step != "browser" }
    }

    fun back() {
        val was = step
        step = if (was == "browser") "doors" else "server"
        trouble = ""
        if (was == "browser") Core.scope.launch { Lib.ask("give up") }
    }

    /** In. A device that's new to the account is confirmed first, or older messages stay shut. */
    private suspend fun come(id: String) {
        step = "done"
        Set.heard = Fmt.now()
        Desk.who()
        Desk.changed()
        Core.scope.launch {
            repeat(20) {
                delay(700)
                if (Desk.accounts?.find { it.id == id }?.waits == true) return@launch Proof.device(id)
            }
        }
        delay(400)
        if (Nav.top.page == "chat-sign") Nav.back()
        fresh("")
    }
}

/** Nobody's signed in yet: the bare pond, and the way in. */
@Composable
internal fun Welcome(e: Entry) = Box(Modifier.fillMaxSize()) {
    Pond(false)
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).statusBarsPadding().imePadding().padding(horizontal = 26.dp)) {
        Spacer(Modifier.height(54.dp))
        Text("Chat over Matrix", style = Type.h1)
        Text("Sign in with a Matrix account from any server. Your conversations are kept encrypted on this phone, and nobody in between can read an encrypted one.", Modifier.padding(top = 12.dp, bottom = 26.dp), ink.ink2, style = Type.body)
        Form()
        Spacer(Modifier.height(40.dp))
    }
}

@Composable
fun SignPage(e: Entry) {
    val again = e.arg
    remember(e) { if (Joining.step != "browser") Joining.fresh(again) }
    Box(Modifier.fillMaxSize()) {
        Pond(false)
        Column(Modifier.fillMaxSize().imePadding()) {
            TopBar("", 0f) {}
            Column(Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(horizontal = 26.dp)) {
                Text(if (again.isEmpty()) "Add an account" else "Sign in again", Modifier.padding(top = 22.dp, bottom = 20.dp), style = Type.h1)
                Form()
                Spacer(Modifier.navigationBarsPadding().height(30.dp))
            }
        }
    }
}

@Composable
private fun Form() {
    val j = Joining
    BackHandler(j.step == "doors" || j.step == "browser") { j.back() }
    AnimatedContent(j.step, transitionSpec = { fadeIn() togetherWith fadeOut() }, label = "sign in") { step ->
        Column(Modifier.fillMaxWidth(), Arrangement.spacedBy(16.dp)) {
            when (step) {
                "server" -> {
                    Field(j.typed, { j.typed = it }, label = "Your address, or your server", hint = "@you:example.org", type = KeyboardType.Email, action = ImeAction.Go, done = { if (j.typed.isNotBlank()) j.look() })
                    Amiss(j.trouble)
                    Button("Continue", Modifier.fillMaxWidth(), on = j.typed.isNotBlank(), busy = j.busy) { j.look() }
                    Text("No account yet? The server you choose makes one for you, on its own website.", color = ink.ink3, style = Type.small)
                }
                "doors" -> {
                    Text(j.home, style = Type.h2, maxLines = 2, overflow = TextOverflow.Ellipsis)
                    Text(if (j.byPassword) "Sign in with your name and password" else "This server signs you in on its own page.", color = ink.ink2, style = Type.body)
                    if (j.byPassword) {
                        // the address you gave may have said the name already
                        val named = remember { j.user.isNotBlank() }
                        Field(j.user, { j.user = it }, label = "Name", type = KeyboardType.Email, action = ImeAction.Next, open = named.not())
                        Field(j.password, { j.password = it }, label = "Password", secret = true, action = ImeAction.Go, open = named, done = { if (j.user.isNotBlank() && j.password.isNotEmpty()) j.enter() })
                    }
                    Amiss(j.trouble)
                    if (j.byPassword) Button("Sign in", Modifier.fillMaxWidth(), on = j.user.isNotBlank() && j.password.isNotEmpty(), busy = j.busy) { j.enter() }
                    if (j.byBrowser) Button("Sign in with the browser", Modifier.fillMaxWidth(), R.drawable.ic_external_link, if (j.byPassword) Kind.Line else Kind.Paper, on = !j.busy, caps = false) { j.browser() }
                    Button("Another server", Modifier.align(Alignment.CenterHorizontally), kind = Kind.Quiet, small = true) { j.back() }
                }
                "browser" -> {
                    Text("Finish in your browser", style = Type.h2)
                    Text("${j.home} has opened there. Tubcal goes on by itself once you've signed in.", color = ink.ink2, style = Type.body)
                    Breathing("Waiting for the browser")
                    Button("Stop", kind = Kind.Line, caps = false) { j.back() }
                }
                else -> Breathing("Getting your conversations")
            }
        }
    }
}

@Composable
internal fun Amiss(text: String) {
    if (text.isNotEmpty()) Text(text, color = ink.shu, style = Type.small)
}

// ── confirming a device, and people ─────────────────────────────────────────

/** Making sure of this phone, and the key that opens your messages without it. */
internal object Proof {
    /** "device", "key", "reset", or nothing. */
    var view by mutableStateOf("")
    var account = ""
        private set
    var others by mutableStateOf(false)
        private set
    var busy by mutableStateOf(false)
        private set
    var trouble by mutableStateOf("")

    /** A key that was just made. It's shown once. */
    var made by mutableStateOf("")
        private set

    fun device(id: String) {
        account = id
        trouble = ""
        others = false
        view = "device"
        Core.scope.launch { others = Lib.ask("devices", "account" to id).asList.objs().any { !it.b("this") && it.b("sure") } }
    }

    private fun go(does: suspend () -> Unit) {
        if (busy) return
        busy = true
        trouble = ""
        Core.scope.launch {
            try {
                does()
            } catch (e: Trouble) {
                if (view.isEmpty()) Say.bad(e.message ?: "") else trouble = e.message ?: ""
            } finally {
                busy = false
            }
        }
    }

    fun other() = go {
        Lib.ask("check own", "account" to account)
        view = ""
    }

    fun use(key: String) = go {
        Lib.ask("recover", "account" to account, "with" to key)
        view = ""
        Desk.who()
        Say.it("This phone is confirmed")
    }

    fun over(password: String) = go {
        Lib.ask("start over", "account" to account, "password" to password)
        view = ""
        key()
    }

    fun make(id: String) {
        account = id
        Say.it("Making a key. It takes a moment.")
        go { key() }
    }

    private suspend fun key() {
        made = Lib.ask("new key", "account" to account).text()
        Nav.open("chat-key")
        Desk.who()
    }

    fun kept() {
        made = ""
    }
}

@Composable
internal fun Checking(e: Entry) {
    if (e.id != Nav.top.id) return
    val c = Desk.check
    if (c != null) return CheckSheet(c)
    if (Proof.view.isNotEmpty()) ProofSheet()
}

@Composable
private fun ProofSheet() = Sheet({ Proof.view = "" }) {
    val p = Proof
    Column(Modifier.padding(horizontal = Gap.edge).padding(bottom = 10.dp), Arrangement.spacedBy(14.dp)) {
        when (p.view) {
            "device" -> {
                Text("Confirm this phone", style = Type.h3)
                Text("Until it's confirmed, it can't read your earlier encrypted messages, and other people see it as one they can't be sure of.", color = ink.ink2, style = Type.body)
                Amiss(p.trouble)
                if (p.others) Button("Use another device of yours", Modifier.fillMaxWidth(), R.drawable.ic_laptop, caps = false, on = !p.busy) { p.other() }
                Button("Use your recovery key", Modifier.fillMaxWidth(), R.drawable.ic_key_round, if (p.others) Kind.Line else Kind.Paper, on = !p.busy, caps = false) { p.trouble = ""; p.view = "key" }
                Button(if (p.others) "I have neither" else "I don't have it", Modifier.align(Alignment.CenterHorizontally), kind = Kind.Quiet, small = true) { p.trouble = ""; p.view = "reset" }
            }
            "key" -> {
                var key by remember { mutableStateOf("") }
                Text("Your recovery key", style = Type.h3)
                Text("It's the long key you were given when your messages were first backed up. A security phrase works too.", color = ink.ink2, style = Type.body)
                Field(key, { key = it }, hint = "Recovery key or phrase", secret = true, open = true, done = { if (key.isNotBlank()) p.use(key) })
                Amiss(p.trouble)
                Button("Use it", Modifier.fillMaxWidth(), on = key.isNotBlank(), busy = p.busy) { p.use(key) }
            }
            "reset" -> {
                var password by remember { mutableStateOf("") }
                Text("Start over with a new identity", style = Type.h3)
                Text("You'll have a new identity and a new recovery key. Encrypted messages that this phone can't read now stay that way. The people you've checked with will see that something changed, and you'll have to check each other again.", color = ink.ink2, style = Type.body)
                Field(password, { password = it }, hint = "Your account's password, if it has one", secret = true)
                Amiss(p.trouble)
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    Button("Not now", Modifier.weight(1f), kind = Kind.Line, caps = false, on = !p.busy) { p.view = "" }
                    Button("Start over", Modifier.weight(1f), kind = Kind.Danger, caps = false, busy = p.busy) { p.over(password) }
                }
            }
        }
    }
}

/** Two devices, seven small pictures. */
@Composable
private fun CheckSheet(c: Check) {
    var busy by remember(c.stage) { mutableStateOf(false) }
    // which of the two it was that nobody had confirmed yet
    val mine = remember(c.account) { Desk.accounts?.find { it.id == c.account }?.waits != false }
    fun say(what: String) {
        busy = true
        Desk.act(what)
    }
    Sheet({
        Desk.check = null
        Desk.act("check close")
    }) {
        Column(Modifier.padding(horizontal = Gap.edge).padding(bottom = 12.dp), Arrangement.spacedBy(14.dp)) {
            val whose = Desk.accounts?.takeIf { it.size > 1 }?.find { it.id == c.account }?.name ?: ""
            if (whose.isNotEmpty()) Kicker(whose)
            Text(
                when (c.stage) {
                    "ask" -> if (c.own) "Is this you?" else "${c.name} asks to check"
                    "wait" -> if (c.own) "Look at your other device" else "Waiting for ${c.name}"
                    "compare" -> "Do these match?"
                    "confirmed" -> "Waiting for the other side"
                    "done" -> if (c.own) if (mine) "This phone is confirmed" else "Your other device is confirmed" else "It's really ${c.name}"
                    else -> "That didn't work out"
                },
                style = Type.h3,
            )
            val words = when (c.stage) {
                "ask" -> if (c.own) "Another device of yours, or one signed in to your account, wants to be confirmed. Go on only if you started this."
                else "${c.user} wants to make sure you're both who you say you are. You'll each see seven small pictures and compare them, best over a call or face to face."
                "wait" -> if (c.own) "Open Matrix on a device where you're already signed in and accept the request there." else "They have to accept it on their side. Both of you keep the conversation open."
                "compare" -> if (c.own) "Your other device should show the same seven pictures in the same order." else "${c.name} should see the same seven pictures in the same order. Ask over a call or face to face, not in this chat."
                "confirmed" -> "You said they match. The other side has to say so too."
                "done" -> if (c.own) "It can read your encrypted messages, and other people can be sure it's yours." else "A small shield beside their name says so from now on."
                else -> c.why
            }
            Text(words, color = ink.ink2, style = Type.body)
            when (c.stage) {
                "ask" -> Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    Button("No", Modifier.weight(1f), kind = Kind.Line, caps = false) { Desk.check = null; Desk.act("check close") }
                    Button("Go on", Modifier.weight(1f), caps = false, busy = busy) { say("check accept") }
                }
                "wait", "confirmed" -> Box(Modifier.fillMaxWidth().height(70.dp), Alignment.Center) { Turning(30.dp) }
                "compare" -> {
                    // four over three, large enough to be sure of
                    c.signs.chunked(4).forEach { row ->
                        Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally)) {
                            row.forEach { s ->
                                Column(Modifier.width(76.dp), Arrangement.spacedBy(5.dp), Alignment.CenterHorizontally) {
                                    Box(Modifier.fillMaxWidth().height(64.dp).background(ink.sunken, RoundedCornerShape(Round.m)), Alignment.Center) { Text(s.sign, style = Type.h1.copy(fontSize = 32.sp)) }
                                    Text(s.name, color = ink.ink2, style = Type.tiny, textAlign = TextAlign.Center, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                }
                            }
                        }
                    }
                    Row(Modifier.padding(top = 6.dp), Arrangement.spacedBy(10.dp)) {
                        Button("They don't", Modifier.weight(1f), kind = Kind.Danger, caps = false, on = !busy) { say("check different") }
                        Button("They match", Modifier.weight(1f), caps = false, busy = busy) { say("check same") }
                    }
                }
                else -> {
                    Box(Modifier.fillMaxWidth().height(64.dp), Alignment.Center) { Glyph(if (c.stage == "done") R.drawable.ic_shield_check else R.drawable.ic_shield_alert, 36.dp, if (c.stage == "done") ink.moss else ink.shu) }
                    Button("Close", Modifier.fillMaxWidth(), kind = Kind.Line, caps = false) { Desk.check = null; Desk.act("check close") { Desk.who() } }
                }
            }
        }
    }
}

/** The key that was just made. It isn't left before it's kept somewhere. */
@Composable
fun KeyPage(e: Entry) {
    val key = remember { Proof.made }
    var kept by remember { mutableStateOf(key.isEmpty()) }
    DisposableEffect(Unit) {
        Window.hidden(true)
        onDispose { if (!Set.lock) Window.hidden(false) }
    }
    BackHandler(!kept) { Say.it("Copy the key, save it or write it down first.") }
    Column(Modifier.fillMaxSize().statusBarsPadding().navigationBarsPadding().verticalScroll(rememberScrollState()).padding(horizontal = 24.dp, vertical = 30.dp), Arrangement.spacedBy(18.dp)) {
        if (key.isEmpty()) return@Column Empty("The key was shown once", "You can make a new one in Settings, on the account's page.", R.drawable.ic_key_round, action = "Back") { Nav.back() }
        Glyph(R.drawable.ic_key_round, 26.dp, ink.ink3)
        Text("Keep this key", style = Type.h1)
        Text("With it you can read your encrypted messages again if you lose every device. Tubcal doesn't keep it and can't show it a second time. Keep it somewhere safe, such as a password manager or on paper.", color = ink.ink2, style = Type.body)
        SelectionContainer {
            Text(key, Modifier.fillMaxWidth().background(ink.sunken, RoundedCornerShape(Round.l)).padding(20.dp), style = Type.body.copy(fontFamily = Face.mono, lineHeight = 26.sp), textAlign = TextAlign.Center)
        }
        Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            Button("Copy", Modifier.weight(1f), R.drawable.ic_copy, Kind.Line, caps = false) { Window.copy(key, secret = true); kept = true }
            Button("Save to a file", Modifier.weight(1f), R.drawable.ic_download, Kind.Line, caps = false) {
                Window.ask(ActivityResultContracts.CreateDocument("text/plain"), "Matrix recovery key.txt") { to: Uri? ->
                    if (to != null) Core.scope.launch {
                        io { Core.app.contentResolver.openOutputStream(to)!!.use { it.write("$key\n".toByteArray()) } }
                        kept = true
                        Say.it("Saved")
                    }
                }
            }
        }
        Button("Done", Modifier.fillMaxWidth(), on = kept) {
            Proof.kept()
            Nav.back()
        }
        if (!kept) Button("I wrote it down", Modifier.fillMaxWidth(), kind = Kind.Quiet, caps = false) { kept = true }
    }
}

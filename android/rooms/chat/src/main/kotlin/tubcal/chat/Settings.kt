package tubcal.chat

import android.media.MediaPlayer
import android.view.SurfaceHolder
import android.view.SurfaceView
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import java.io.File
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.serialization.Serializable
import tubcal.R
import tubcal.core.*
import tubcal.core.Entry
import tubcal.ui.*
import tubcal.ui.Trouble

@Composable
internal fun ChatSettings() {
    val accounts = Desk.accounts.orEmpty()
    Group("Accounts") {
        accounts.forEach { a ->
            Row(Modifier.fillMaxWidth().press { Nav.open("chat-account:${a.id}") }.padding(horizontal = 18.dp, vertical = 12.dp), Arrangement.spacedBy(14.dp), Alignment.CenterVertically) {
                Who(a.face, a.user, 38.dp)
                Column(Modifier.weight(1f), Arrangement.spacedBy(1.dp)) {
                    Text(a.name, style = Type.body, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Text(a.state.ifEmpty { a.user }, color = if (a.bad) ink.shu else ink.ink3, style = Type.small, maxLines = 2, overflow = TextOverflow.Ellipsis)
                }
                Glyph(R.drawable.ic_chevron_right, 16.dp, ink.ink4)
            }
        }
        Setting(if (accounts.isEmpty()) "Sign in" else "Add an account", if (accounts.isEmpty()) "" else "Every account's conversations are shown together.", R.drawable.ic_plus, does = { Nav.open("chat-sign") })
    }
    Group("New messages") {
        Choose("While Tubcal is closed", about = WAYS, options = ways, on = Set.closed.ifEmpty { "15" }) { v -> if (v == "off") Set.closed = v else Window.notices { Set.closed = v } }
        Choose("Tell me about", options = listOf("people" to "Messages from people, and my name", "all" to "Every message", "none" to "Nothing"), on = Set.notify) { v -> if (v == "none") Set.notify = v else Window.notices { Set.notify = v } }
        Switch("Show the message in the notice", "Off, a notice says who wrote and where, not what.", Set.words && !Set.lock, Set.notify != "none" && !Set.lock) { Set.words = it }
    }
    Group("Private") {
        Switch("Tell people when you've read their messages", "Off, only your own devices know how far you've read.", Set.receipts) { Set.receipts = it }
        Switch("Show when you're writing", value = Set.typing) { Set.typing = it }
        Switch("Take hidden details out of pictures and videos", "Where and when a picture was taken, and with what, are removed before it's sent, and its file name isn't sent either. Formats Tubcal can't clean are marked before you send them.", Set.strip) { Set.strip = it }
        Switch("Only send to confirmed devices", "A device its owner hasn't confirmed can't read what you write. Off, every device of the people in a room can.", Set.strict) { Set.strict = it }
        Switch("Show pictures on invitations", "Off, an invitation's picture isn't loaded until you accept.", Set.invites) { Set.invites = it }
        Switch("Lock Chat", "It opens with this phone's own lock, and shuts a minute after you leave Tubcal. Notices then don't say who wrote.", Set.lock) { on ->
            if (!Door.can) Say.bad("Set a screen lock on this phone first.")
            else Door.ask(if (on) "Lock Chat" else "Take the lock off") {
                Door.open = true
                Set.lock = on
            }
        }
    }
    Group("How it looks") {
        Choose("Messages", "Slips of paper on two sides, or one column with the names in its margin.", listOf("auto" to "By kind", "slips" to "Slips", "column" to "A column"), Set.look, "By kind: slips for two people, a column for groups.") { Set.look = it }
        Slide("Size of the words", Set.size.toFloat(), 11f..22f, 1f, { "${it.toInt()}" }) { Set.size = it.toInt() }
        Switch("A pond", "Water behind the room, with a ring when a message comes or goes.", Set.pond) { Set.pond = it }
    }
}

// ── an account ──────────────────────────────────────────────────────────────

@Serializable
private data class Device(val id: String, val name: String = "", val seen: String = "", val `this`: Boolean = false, val sure: Boolean = false)

@Composable
fun AccountPage(e: Entry) {
    val id = e.arg
    val a = Desk.accounts?.find { it.id == id } ?: return Page("Account") { Empty("This account isn't here any more") }
    val devices = e.load { Lib.ask("devices", "account" to id).to<List<Device>>() }
    LaunchedEffect(a.confirmed) { if (devices.value != null) devices.again() }
    var sheet by remember { mutableStateOf("") }
    Page("") {
        Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(bottom = 30.dp)) {
            Column(Modifier.fillMaxWidth().padding(horizontal = 30.dp, vertical = 10.dp), Arrangement.spacedBy(6.dp), Alignment.CenterHorizontally) {
                Who(a.face, a.user, 92.dp)
                Text(a.name, Modifier.padding(top = 8.dp), style = Type.h2, textAlign = TextAlign.Center)
                Text(a.user, Modifier.press(CircleShape, label = "Copy your address") { Window.copy(a.user) }.padding(horizontal = 10.dp, vertical = 4.dp), ink.ink3, style = Type.small)
                if (a.state.isNotEmpty()) Text(a.state, color = if (a.bad) ink.shu else ink.ink2, style = Type.small, textAlign = TextAlign.Center)
            }
            if (a.out) return@Column Group {
                Setting("Sign in again", "Its server ended the session.", R.drawable.ic_log_out, does = { Nav.open("chat-sign:${a.user}") })
                Setting("Take it off this phone", icon = R.drawable.ic_trash_2, does = { sheet = "out" })
            }
            Group("You") {
                Setting("Your name", a.name, R.drawable.ic_pencil, does = { sheet = "name" })
                if (a.waits || !a.confirmed) Setting("Confirm this phone", "Until then it can't read your earlier encrypted messages.", R.drawable.ic_shield_alert, does = { Proof.device(id) })
                else Setting("This phone is confirmed", "It can read your encrypted messages, and other people can be sure it's yours.", R.drawable.ic_shield_check)
                Setting(
                    "Recovery key", when (a.recovery) {
                        "off" -> "There isn't one. If you lose every device, your encrypted messages are lost."
                        "part" -> "Confirm this phone first: until then it doesn't know the keys that go in the backup."
                        else -> "It opens your encrypted messages if you lose every device."
                    }, R.drawable.ic_key_round, does = { sheet = "key" })
            }
            Group("Signed in on") {
                devices.trouble?.let { Trouble(it, Modifier.padding(14.dp)) { devices.again() } }
                if (devices.value == null && devices.trouble == null) Box(Modifier.fillMaxWidth().padding(20.dp), Alignment.Center) { Breathing() }
                devices.value?.forEach { d -> Setting(d.name.ifEmpty { d.id }, listOf(d.seen, if (d.sure) "" else if (d.seen.isEmpty()) "Not confirmed" else "not confirmed").filter { it.isNotEmpty() }.joinToString(" · "), if (d.`this`) R.drawable.ic_smartphone else R.drawable.ic_laptop) { if (d.sure) Glyph(R.drawable.ic_shield_check, 16.dp, ink.moss, label = "Confirmed") } }
            }
            Group { Setting("Sign out", "Its conversations and keys are deleted from this phone.", R.drawable.ic_log_out, does = { sheet = "out" }) }
        }
    }
    val away = { sheet = "" }
    when (sheet) {
        "name" -> Sheet(away) { close ->
            var name by remember { mutableStateOf(a.name) }
            SheetTitle("Your name", note = "Everybody you share a room with sees it.")
            Column(Modifier.padding(horizontal = Gap.edge), Arrangement.spacedBy(10.dp)) {
                Field(name, { name = it }, open = true)
                Button("Save", Modifier.fillMaxWidth(), on = name.isNotBlank() && name.trim() != a.name) { close { Desk.act("name", "account" to id, "name" to name.trim()) { Desk.who() } } }
            }
        }
        "key" -> if (a.recovery == "off") Sure("Make a recovery key?", "It opens your encrypted messages if you lose every device. It's shown once.", "Make it", away, danger = false) { Proof.make(id) }
        else Sure("Make a new recovery key?", "The one you have stops working. The new one is shown once.", "Make it", away, danger = false) { Proof.make(id) }
        "out" -> Sure(
            "Sign out of ${a.name}?", if (a.recovery != "on" || !a.confirmed) "Its conversations and keys are deleted from this phone. Without a recovery key or another device, earlier encrypted messages can't be read again." else "Its conversations and keys are deleted from this phone. You can sign in again at any time.",
            "Sign out", away,
        ) {
            Core.scope.launch {
                Lib.ask("sign out", "account" to id)
                Desk.who()
                Desk.changed()
                if (Nav.top.page == "chat-account") Nav.back()
            }
        }
    }
}

// ── a video, on its own ─────────────────────────────────────────────────────

internal object Clip {
    var file: File? = null
    var name = ""
}

/** A video out of a message. It was opened for this and goes when you leave. */
@Composable
fun VideoPage(e: Entry) {
    val f = Clip.file
    if (f == null || !f.exists()) return LaunchedEffect(Unit) { Nav.back() }
    var on by remember { mutableStateOf(false) }
    var ratio by remember { mutableFloatStateOf(16f / 9f) }
    var at by remember { mutableIntStateOf(0) }
    var long by remember { mutableIntStateOf(0) }
    var bars by remember { mutableStateOf(true) }
    val p = remember { MediaPlayer() }
    Window.OwnBars(true)
    LaunchedEffect(bars) { Window.hideBars(!bars) }
    LaunchedEffect(on, bars) {
        Window.stayAwake(on)
        if (on && bars) {
            delay(2_600)
            bars = false
        }
    }
    LaunchedEffect(on) {
        while (on) {
            at = p.currentPosition
            delay(100)
        }
    }
    LaunchedEffect(Core.shown) {
        if (!Core.shown && on) {
            p.pause()
            on = false
        }
    }
    DisposableEffect(Unit) {
        Modules.sounds("chat")
        Voice.pause()
        onDispose {
            p.release()
            Window.hideBars(false)
            Window.stayAwake(false)
            f.delete()
        }
    }
    fun turn() {
        if (on) p.pause() else p.start()
        on = !on
        bars = true
    }
    Box(Modifier.fillMaxSize().background(Color.Black).pointerInput(Unit) { detectTapGestures { bars = !bars } }) {
        AndroidView({ c ->
            SurfaceView(c).apply {
                holder.addCallback(object : SurfaceHolder.Callback {
                    var ready = false
                    override fun surfaceCreated(h: SurfaceHolder) {
                        p.setDisplay(h)
                        if (ready) return
                        ready = true
                        p.setOnVideoSizeChangedListener { _, w, t -> if (w > 0 && t > 0) ratio = w.toFloat() / t }
                        p.setOnPreparedListener {
                            long = it.duration
                            it.start()
                            on = true
                        }
                        p.setOnCompletionListener { on = false; bars = true; at = long }
                        p.setOnErrorListener { _, _, _ ->
                            Say.bad("This phone can't play that video. It can be saved or shared.")
                            Nav.back()
                            true
                        }
                        runCatching {
                            p.setDataSource(f.path)
                            p.prepareAsync()
                        }.onFailure { Say.bad("This phone can't play that video. It can be saved or shared.") }
                    }

                    override fun surfaceChanged(h: SurfaceHolder, format: Int, w: Int, t: Int) {}
                    override fun surfaceDestroyed(h: SurfaceHolder) { runCatching { p.setDisplay(null) } }
                })
            }
        }, Modifier.align(Alignment.Center).aspectRatio(ratio))
        AnimatedVisibility(bars, Modifier.matchParentSize(), fadeIn(), fadeOut()) {
            Box(Modifier.fillMaxSize().background(Brush.verticalGradient(0f to Color(0x99000000), 0.25f to Color.Transparent, 0.75f to Color.Transparent, 1f to Color(0xB3000000))).systemBarsPadding()) {
                Row(Modifier.fillMaxWidth().padding(4.dp), verticalAlignment = Alignment.CenterVertically) {
                    RoundButton(R.drawable.ic_arrow_left, "Back", tint = Stage.ink) { Nav.back() }
                    Text(Clip.name, Modifier.weight(1f).padding(end = 16.dp), Stage.ink, style = Type.small, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
                Box(Modifier.align(Alignment.Center).size(68.dp).background(Color(0x8C000000), CircleShape).press(CircleShape, label = if (on) "Pause" else "Play") { turn() }, Alignment.Center) { Glyph(if (on) R.drawable.ic_pause_fill else R.drawable.ic_play_fill, 24.dp, Color.White, label = if (on) "Pause" else "Play") }
                Row(Modifier.align(Alignment.BottomCenter).fillMaxWidth().padding(horizontal = 18.dp, vertical = 12.dp), Arrangement.spacedBy(14.dp), Alignment.CenterVertically) {
                    fun go(x: Float, w: Int) {
                        at = (long * (x / w).coerceIn(0f, 1f)).toInt()
                        p.seekTo(at.toLong(), MediaPlayer.SEEK_CLOSEST)
                    }
                    Text(Fmt.length(at / 1000.0).ifEmpty { "0:00" }, color = Stage.ink, style = Type.tiny)
                    Canvas(
                        Modifier.weight(1f).height(38.dp).semantics { contentDescription = "Where you are" }.pointerInput(long) { detectTapGestures { go(it.x, size.width) } }
                            .pointerInput(long) { detectHorizontalDragGestures { c, _ -> c.consume(); go(c.position.x, size.width) } },
                    ) {
                        val y = size.height / 2
                        val x = if (long > 0) size.width * at / long else 0f
                        drawLine(Color(0x59FFFFFF), Offset(0f, y), Offset(size.width, y), 3.dp.toPx())
                        drawLine(Stage.ink, Offset(0f, y), Offset(x, y), 3.dp.toPx())
                        drawCircle(Stage.ink, 7.dp.toPx(), Offset(x, y))
                    }
                    Text(Fmt.length(long / 1000.0), color = Stage.ink, style = Type.tiny)
                }
            }
        }
    }
}

package tubcal.computer

import android.Manifest
import androidx.camera.camera2.Camera2Config
import androidx.camera.compose.CameraXViewfinder
import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.ImageProxy
import androidx.camera.core.Preview
import androidx.camera.core.SurfaceRequest
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.lifecycle.awaitInstance
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.OffsetMapping
import androidx.compose.ui.text.input.TransformedText
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.LocalLifecycleOwner
import com.google.zxing.BinaryBitmap
import com.google.zxing.DecodeHintType
import com.google.zxing.PlanarYUVLuminanceSource
import com.google.zxing.ReaderException
import com.google.zxing.common.HybridBinarizer
import com.google.zxing.qrcode.QRCodeReader
import java.util.concurrent.Executors
import kotlinx.coroutines.launch
import tubcal.R
import tubcal.core.*
import tubcal.core.Entry
import tubcal.ui.*
import tubcal.ui.Trouble

// ── linking ─────────────────────────────────────────────────────────────────

/** One linking, from the code to the things that come over. */
private class Linking {
    var busy by mutableStateOf(false)
    var trouble by mutableStateOf<String?>(null)
    var done by mutableStateOf(false)

    fun knock(code: String) {
        if (busy || done) return
        busy = true
        trouble = null
        Core.scope.launch {
            try {
                Link.knock(code)
                done = true
            } catch (e: Exception) {
                trouble = e.words()
            } finally {
                busy = false
            }
        }
    }
}

@Composable
fun LinkPage(e: Entry) {
    val w = e.keep("linking") { Linking() }
    if (w.done) Linked() else Asked(w)
}

@Composable
private fun Asked(w: Linking) {
    var typed by rememberSaveable { mutableStateOf("") }
    var camera by remember { mutableStateOf(Window.may(Manifest.permission.CAMERA)) }
    LifecycleResumeEffect(Unit) {
        camera = Window.may(Manifest.permission.CAMERA)
        onPauseOrDispose {}
    }
    val go = { if (typed.length == 16) w.knock(typed) }
    Column(Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal + WindowInsetsSides.Bottom))) {
        TopBar("")
        Column(Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(horizontal = Gap.edge).padding(top = 14.dp, bottom = 24.dp), Arrangement.spacedBy(18.dp)) {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Title("Link to your computer", Type.h2)
                Text("In Tubcal on the computer, open Settings, then Phone, and press “Link a phone”. It shows a code for this one to read.", color = ink.ink2, style = Type.body)
            }
            Box(Modifier.fillMaxWidth().aspectRatio(1f).clip(RoundedCornerShape(Round.l)).background(Stage.panel), Alignment.Center) {
                when {
                    w.busy -> Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(16.dp)) {
                        Turning(26.dp, Stage.ink2)
                        Text("Asking your computer…", color = Stage.ink2, style = Type.small)
                    }
                    camera -> {
                        Eye { w.knock(it) }
                        Corners()
                    }
                    else -> Column(Modifier.padding(28.dp), Arrangement.spacedBy(16.dp), Alignment.CenterHorizontally) {
                        Glyph(R.drawable.ic_camera, 26.dp, Stage.ink3)
                        Text("The camera reads the code. Its picture stays on this phone and isn't kept.", color = Stage.ink2, style = Type.small, textAlign = TextAlign.Center)
                        Button("Use the camera") { Window.with(Manifest.permission.CAMERA, "Without the camera, type the code below.") { camera = true } }
                    }
                }
            }
            w.trouble?.let { Trouble(it) }
            Field(
                typed, { typed = it.uppercase().filter(Char::isLetterOrDigit).take(16) }, label = "Or type the code", hint = "XXXX-XXXX-XXXX-XXXX",
                type = KeyboardType.Password, drawn = Fours, end = { if (typed.length == 16) Button("Link", small = true, busy = w.busy) { go() } }, done = { go() },
            )
            Text("The two talk to each other directly where they can, and through a relay (iroh's) where they can't. Everything between them is encrypted: the relay sees the internet addresses of both, and nothing else.", color = ink.ink3, style = Type.small)
        }
    }
}

/** The code as the computer writes it. The dashes are only drawn: put in as you type, they'd push the cursor about. */
private object Fours : VisualTransformation {
    override fun filter(text: AnnotatedString) = TransformedText(
        AnnotatedString(text.text.chunked(4).joinToString("-")),
        object : OffsetMapping {
            override fun originalToTransformed(offset: Int) = offset + (offset - 1).coerceAtLeast(0) / 4
            override fun transformedToOriginal(offset: Int) = offset - offset / 5
        },
    )
}

/** What the camera sees, and the first of Tubcal's codes in it. */
@Composable
private fun Eye(found: (String) -> Unit) {
    val context = LocalContext.current
    val owner = LocalLifecycleOwner.current
    val tell by rememberUpdatedState(found)
    var view by remember { mutableStateOf<SurfaceRequest?>(null) }
    var trouble by remember { mutableStateOf(false) }
    LaunchedEffect(owner) {
        val thread = Executors.newSingleThreadExecutor()
        var on: ProcessCameraProvider? = null
        try {
            runCatching { ProcessCameraProvider.configureInstance(Camera2Config.defaultConfig()) } // once in a process
            val all = ProcessCameraProvider.awaitInstance(context).also { on = it }
            val shows = Preview.Builder().build().apply { setSurfaceProvider { view = it } }
            val reads = ImageAnalysis.Builder().setBackpressureStrategy(ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST).build()
            reads.setAnalyzer(thread) { frame ->
                val words = frame.use(::read) ?: return@setAnalyzer
                val code = runCatching { Lib.now("tidy", of("code" to words)).text() }.getOrDefault("")
                if (code.isNotEmpty()) Core.ui { tell(code) }
            }
            all.unbindAll()
            all.bindToLifecycle(owner, if (all.hasCamera(CameraSelector.DEFAULT_BACK_CAMERA)) CameraSelector.DEFAULT_BACK_CAMERA else CameraSelector.DEFAULT_FRONT_CAMERA, shows, reads)
            kotlinx.coroutines.awaitCancellation()
        } catch (e: kotlinx.coroutines.CancellationException) {
            throw e
        } catch (e: Exception) {
            android.util.Log.w("tubcal", "camera", e)
            trouble = true
        } finally {
            on?.unbindAll()
            thread.shutdown()
        }
    }
    view?.let { CameraXViewfinder(it, Modifier.fillMaxSize().semantics { contentDescription = "The camera, looking for the code on the computer's screen" }) }
    if (trouble) Text("The camera can't be opened. Type the code below.", Modifier.padding(28.dp), Stage.ink2, style = Type.small, textAlign = TextAlign.Center)
}

private val reader = QRCodeReader()

private fun read(frame: ImageProxy): String? {
    val p = frame.planes[0]
    val bytes = ByteArray(p.rowStride * frame.height)
    p.buffer.get(bytes, 0, minOf(p.buffer.remaining(), bytes.size))
    val light = PlanarYUVLuminanceSource(bytes, p.rowStride, frame.height, 0, 0, frame.width, frame.height, false)
    return try {
        reader.decode(BinaryBitmap(HybridBinarizer(light)), mapOf(DecodeHintType.TRY_HARDER to true)).text
    } catch (_: ReaderException) {
        null
    }
}

/** Where to hold the code. */
@Composable
private fun Corners() = Canvas(Modifier.fillMaxSize().padding(46.dp)) {
    val r = 18.dp.toPx()
    val l = 40.dp.toPx()
    val pen = Stroke(2.5.dp.toPx(), cap = StrokeCap.Round)
    for ((x, y) in listOf(0f to 0f, 1f to 0f, 0f to 1f, 1f to 1f)) {
        val (cx, cy) = x * size.width to y * size.height
        val (dx, dy) = (if (x == 0f) 1 else -1) to (if (y == 0f) 1 else -1)
        val p = Path().apply {
            moveTo(cx, cy + dy * l)
            lineTo(cx, cy + dy * r)
            quadraticTo(cx, cy, cx + dx * r, cy)
            lineTo(cx + dx * l, cy)
        }
        drawPath(p, Stage.ink, style = pen)
    }
}

/** It's done: what happens now. */
@Composable
private fun Linked() = Column(Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.safeDrawing).padding(horizontal = Gap.edge).padding(vertical = 28.dp), Arrangement.spacedBy(16.dp), Alignment.CenterHorizontally) {
    Spacer(Modifier.weight(1f))
    Two(Link.here, Step.busy, Modifier.fillMaxWidth().height(150.dp))
    Title("Linked to ${Link.name}", Type.h2, align = TextAlign.Center)
    val words = when {
        Step.busy -> "Bringing your things into step. This can take a minute the first time."
        Step.trouble != null -> Step.trouble!!
        Set.stepped > 0 -> listOfNotNull(
            Step.came.takeIf { it > 0 }?.let { "${Fmt.many(it, "thing")} came from the computer" },
            Step.went.takeIf { it > 0 }?.let { "${if (Step.came > 0) "" else "${Fmt.many(it, "thing")} went over"}${if (Step.came > 0) "$it went over" else ""}" },
        ).joinToString(", and ").ifEmpty { "Both have the same already" } + "."
        else -> "Connecting…"
    }
    Text(words, color = ink.ink2, style = Type.body, textAlign = TextAlign.Center)
    Spacer(Modifier.weight(1.3f))
    if (Link.facts.b("asks") && Link.facts.obj("assistant").b("ready") && !Modules.has("assistant")) Text("The Assistant on the computer can answer here, too. Its room is under Settings, Add or take off.", color = ink.ink3, style = Type.small, textAlign = TextAlign.Center)
    Button("Done", Modifier.fillMaxWidth()) { Nav.back() }
}

// ── the drawing ─────────────────────────────────────────────────────────────

/** The computer and the phone, and the thread between them: whole while they're connected, and moving while something goes over. */
@Composable
private fun Two(here: Boolean, busy: Boolean, modifier: Modifier = Modifier) {
    val still = LocalStill.current
    val pen = ink.ink
    val pale = ink.ink4
    val fill = ink.panel2
    val lit = ink.moss
    val near by animateFloatAsState(if (here) 1f else 0f, tween(if (still) 0 else 900), label = "near")
    val go = if (busy && !still) rememberInfiniteTransition(label = "going").animateFloat(0f, 1f, infiniteRepeatable(tween(1900, easing = LinearEasing)), label = "going") else null
    Canvas(modifier.semantics { contentDescription = if (here) "Connected" else "Not connected" }) {
        val u = size.height / 100f
        val mid = size.width / 2
        val line = Stroke(1.6.dp.toPx(), cap = StrokeCap.Round)
        // the ground they stand on
        drawLine(pale.copy(alpha = .5f), Offset(mid - 128 * u, 86 * u), Offset(mid + 128 * u, 86 * u), 1.dp.toPx(), StrokeCap.Round)
        // the computer
        val c = Offset(mid - 104 * u, 26 * u)
        box(c, Size(72 * u, 47 * u), 5 * u, fill, pen, line)
        drawLine(pale, c + Offset(10 * u, 13 * u), c + Offset(34 * u, 13 * u), line.width, StrokeCap.Round)
        drawLine(pale.copy(alpha = .6f), c + Offset(10 * u, 21 * u), c + Offset(50 * u, 21 * u), line.width, StrokeCap.Round)
        drawLine(pale.copy(alpha = .6f), c + Offset(10 * u, 28 * u), c + Offset(43 * u, 28 * u), line.width, StrokeCap.Round)
        val base = Path().apply {
            moveTo(c.x - 8 * u, 80 * u)
            lineTo(c.x + 80 * u, 80 * u)
            lineTo(c.x + 74 * u, 73 * u)
            lineTo(c.x - 2 * u, 73 * u)
            close()
        }
        drawPath(base, fill)
        drawPath(base, pen, style = line)
        // the phone
        val p = Offset(mid + 62 * u, 24 * u)
        box(p, Size(31 * u, 58 * u), 6 * u, fill, pen, line)
        drawLine(pale, p + Offset(11 * u, 52 * u), p + Offset(20 * u, 52 * u), line.width, StrokeCap.Round)
        drawLine(pale, p + Offset(7 * u, 12 * u), p + Offset(19 * u, 12 * u), line.width, StrokeCap.Round)
        drawLine(pale.copy(alpha = .6f), p + Offset(7 * u, 19 * u), p + Offset(24 * u, 19 * u), line.width, StrokeCap.Round)
        // the thread hangs lower while nobody holds the other end
        val a = Offset(c.x + 72 * u, 48 * u)
        val b = Offset(p.x, 48 * u)
        val low = 48 * u + (26 - 16 * near) * u
        fun at(t: Float): Offset {
            val q = 1 - t
            return Offset(q * q * a.x + 2 * q * t * mid + t * t * b.x, q * q * a.y + 2 * q * t * low + t * t * b.y)
        }
        val thread = Path().apply {
            moveTo(a.x, a.y)
            quadraticTo(mid, low, b.x, b.y)
        }
        drawPath(thread, pale, style = Stroke(line.width, cap = StrokeCap.Round, pathEffect = PathEffect.dashPathEffect(floatArrayOf(1f, 5 * u))))
        if (near > 0) drawPath(thread, lit.copy(alpha = near), style = line)
        go?.value?.let { t ->
            for (k in 0..1) {
                val x = (t + k * .5f) % 1f
                drawCircle(lit, 2.6f * u, at(if (k == 0) x else 1 - x), alpha = (minOf(x, 1 - x) * 6).coerceIn(0f, 1f))
            }
        }
        drawCircle(if (here) lit else pale, 2.2f * u, a)
        drawCircle(if (here) lit else pale, 2.2f * u, b)
    }
}

private fun DrawScope.box(at: Offset, size: Size, round: Float, fill: androidx.compose.ui.graphics.Color, pen: androidx.compose.ui.graphics.Color, line: Stroke) {
    drawRoundRect(fill, at, size, CornerRadius(round))
    drawRoundRect(pen, at, size, CornerRadius(round), line)
}

// ── Settings ────────────────────────────────────────────────────────────────

@Composable
internal fun Settled() = Column {
    val linked = Link.linked
    val scope = rememberCoroutineScope()
    var sure by remember { mutableStateOf(false) }
    LaunchedEffect(Link.here) { if (Link.here) runCatching { Link.hello() } }
    if (linked == null) return@Column
    Two(Link.here, Step.busy, Modifier.fillMaxWidth().padding(top = 10.dp).height(136.dp))
    Column(Modifier.fillMaxWidth().padding(horizontal = Gap.edge).padding(top = 12.dp), Arrangement.spacedBy(6.dp), Alignment.CenterHorizontally) {
        Title(if (linked) Link.name else "No computer yet", Type.name, align = TextAlign.Center)
        Text(
            when {
                !linked -> "Linked to Tubcal on your computer, this phone has the same things in its rooms, and can ask the Assistant there."
                Link.here -> if (Link.facts.b("direct")) "Connected directly" else "Connected through a relay"
                Link.why.isNotEmpty() -> Link.why
                else -> "Looking for it…"
            },
            color = ink.ink2, style = Type.small, textAlign = TextAlign.Center,
        )
        if (!linked) Button("Link to a computer", Modifier.padding(top = 12.dp), icon = R.drawable.ic_link) { Nav.open("computer") }
    }
    if (!linked) return@Column
    Group("Your things") {
        Switch("Keep them in step", "What you follow, save and stop in the middle of is the same here and there. Sign-ins to Mail and Chat are never copied.", Set.step) { Set.step = it }
        if (Set.step) Setting("In step", when {
            Step.busy -> "Just now…"
            Prefs.private -> "Not during a private session"
            Step.trouble != null -> Step.trouble!!
            Set.stepped > 0 -> Fmt.ago(Set.stepped).replaceFirstChar(Char::uppercase)
            else -> "Not yet"
        }) { Button("Now", kind = Kind.Line, small = true, busy = Step.busy, on = !Prefs.private) { Core.scope.launch { Step.run() } } }
    }
    if (Link.facts.isNotEmpty()) Group("What the computer lets this phone do") {
        val mind = Link.facts.obj("assistant")
        May("Ask the Assistant", when {
            !Link.facts.b("asks") -> "Switched off there, in Settings, Phone"
            mind.isEmpty() -> "The Assistant isn't on the computer"
            !mind.b("ready") -> mind.s("trouble").ifEmpty { "It isn't set up there yet" }
            else -> mind.s("mind")
        }, Link.facts.b("asks") && mind.b("ready"))
        May("Use its AniList sign-in", if (Computer.lends) "Only if you ask for it, in Settings, AniList" else "The computer isn't signed in to AniList", Computer.lends)
        May("Reach Proton Mail Bridge", if (Link.facts.b("bridge")) "For a Proton account in Mail" else "Switched off there, in Settings, Phone", Link.facts.b("bridge"))
    }
    Group {
        Setting("Link to another computer", "This one is forgotten then", does = { Nav.open("computer") }) { Glyph(R.drawable.ic_chevron_right, 16.dp, ink.ink4) }
        Setting("Unlink", "Linked ${Fmt.date(Link.since)}", does = { sure = true })
    }
    if (sure) Sure("Unlink ${Link.name}?", "What came from it stays on this phone. To link them again you need a new code.", "Unlink", { sure = false }) { scope.launch { Link.unlink() } }
}

@Composable
private fun May(title: String, words: String, on: Boolean) = Setting(title, words) { Glyph(if (on) R.drawable.ic_check else R.drawable.ic_minus, 17.dp, if (on) ink.moss else ink.ink4, label = if (on) "Yes" else "No") }

// ── Today ───────────────────────────────────────────────────────────────────

@Composable
internal fun Invite() = Slip(Modifier.fillMaxWidth().padding(start = Gap.edge, top = 24.dp, end = Gap.edge)) {
    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Two(false, false, Modifier.fillMaxWidth().height(96.dp))
        Text("Link this phone to your computer", style = Type.strong)
        Text("What you follow there comes here, and you go on wherever you stopped.", color = ink.ink2, style = Type.small)
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Button("Link them", small = true) { Nav.open("computer") }
            Button("Not now", kind = Kind.Quiet, small = true) { Set.later = true }
        }
    }
}

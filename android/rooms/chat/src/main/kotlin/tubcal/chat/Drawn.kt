package tubcal.chat

import android.app.KeyguardManager
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.BitmapShader
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Shader
import android.hardware.biometrics.BiometricManager
import android.hardware.biometrics.BiometricPrompt
import android.os.Build
import android.os.CancellationSignal
import android.os.ParcelFileDescriptor
import android.os.SystemClock
import android.util.LruCache
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import coil3.ComponentRegistry
import coil3.ImageLoader
import coil3.compose.AsyncImage
import coil3.decode.DataSource
import coil3.decode.ImageSource
import coil3.fetch.FetchResult
import coil3.fetch.Fetcher
import coil3.fetch.SourceFetchResult
import coil3.key.Keyer
import coil3.request.Options
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import okio.Buffer
import tubcal.R
import tubcal.core.Core
import tubcal.ui.*

/** A picture out of a conversation, by the address the Rust half gave it. It's opened in memory and never written down. */
data class Art(val url: String)

internal class Drawn(private val url: String, private val o: Options) : Fetcher {
    override suspend fun fetch(): FetchResult = SourceFetchResult(ImageSource(Buffer().write(bytes(url)), o.fileSystem), null, DataSource.NETWORK)

    object Factory : Fetcher.Factory<Art> {
        override fun create(data: Art, options: Options, imageLoader: ImageLoader): Fetcher = Drawn(data.url, options)
    }

    object Key : Keyer<Art> {
        override fun key(data: Art, options: Options) = data.url
    }

    companion object {
        /** The bytes come through a pipe: Rust writes them at one end, and closes it. */
        suspend fun bytes(url: String): ByteArray = through { Lib.ask("bytes", "url" to url, "fd" to it) }

        suspend fun through(does: suspend (fd: Int) -> Unit): ByteArray = coroutineScope {
            val (read, write) = ParcelFileDescriptor.createPipe()
            val got = async(Dispatchers.IO) { ParcelFileDescriptor.AutoCloseInputStream(read).use { it.readBytes() } }
            does(write.detachFd())
            got.await()
        }

        /** Somebody's face, cut round, for a notice. */
        suspend fun round(url: String): Bitmap? {
            val b = bytes(url).let { BitmapFactory.decodeByteArray(it, 0, it.size) } ?: return null
            val side = minOf(b.width, b.height)
            return Bitmap.createBitmap(side, side, Bitmap.Config.ARGB_8888).also { to ->
                val p = Paint(Paint.ANTI_ALIAS_FLAG).apply { shader = BitmapShader(b, Shader.TileMode.CLAMP, Shader.TileMode.CLAMP) }
                Canvas(to).drawCircle(side / 2f, side / 2f, side / 2f, p)
            }
        }
    }
}

// ── faces ───────────────────────────────────────────────────────────────────

/** The small drawn sign that stands for whoever has no picture: always the same one for the same address. */
private object Crests {
    private val kept = LruCache<String, ImageBitmap>(240)
    fun has(id: String, side: Int): ImageBitmap? = kept["$side $id"]

    suspend fun get(id: String, side: Int): ImageBitmap = has(id, side) ?: run {
        val a = Drawn.through { Lib.ask("crest", "id" to id, "side" to side, "fd" to it) }
        Bitmap.createBitmap(IntArray(side * side) { (a[it].toInt() and 0xff) shl 24 }, side, side, Bitmap.Config.ARGB_8888).asImageBitmap().also { kept.put("$side $id", it) }
    }
}

/** Somebody's picture, or their sign. People are round, rooms are a tile with soft corners. */
@Composable
internal fun Who(face: String, crest: String, size: Dp, modifier: Modifier = Modifier, tile: Boolean = false) {
    var here by remember(face) { mutableStateOf(false) }
    val context = LocalContext.current
    val sign = size * if (tile) 0.74f else 0.8f
    val px = with(LocalDensity.current) { sign.roundToPx() }.coerceIn(16, 256)
    Box(modifier.size(size).clip(if (tile) RoundedCornerShape(size * 0.24f) else CircleShape).background(if (ink.dark) Color(0xFF2B2D31) else Color(0xFFF4F1EA)), Alignment.Center) {
        if (!here && crest.isNotEmpty()) {
            val c by produceState(Crests.has(crest, px), crest, px) { value = runCatching { Crests.get(crest, px) }.getOrNull() }
            c?.let { Image(it, null, Modifier.size(sign), colorFilter = ColorFilter.tint(ink.ink2)) }
        }
        if (face.isNotEmpty()) AsyncImage(remember(face) { picture(context, Art(face)) }, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop, onSuccess = { here = true })
    }
}

// ── the pond ────────────────────────────────────────────────────────────────

/** The water under the room: a message sends a ring across it, and then it's still again. */
internal object Water {
    class Ring(val x: Float, val y: Float, val at: Long, val strong: Float)

    val rings = ArrayDeque<Ring>()
    var busy by mutableStateOf(false)
        private set
    private var turn = 0

    /** Theirs falls far out, yours near you. */
    fun ring(mine: Boolean) {
        turn++
        val a = turn * 0.618f % 1f
        val b = turn * 0.414f % 1f
        if (mine) fall(0.52f + 0.26f * a, 0.72f + 0.12f * b, 1f) else fall(0.2f + 0.36f * a, 0.22f + 0.26f * b, 0.85f)
    }

    fun fall(x: Float, y: Float, strong: Float = 0.9f) {
        if (rings.size == 6) rings.removeFirst()
        rings += Ring(x, y, SystemClock.uptimeMillis(), strong)
        busy = true
        Core.scope.launch {
            delay(LASTS)
            busy = rings.any { SystemClock.uptimeMillis() - it.at < LASTS }
        }
    }

    const val LASTS = 7_000L
}

/** The pond, with the page's own paper laid over it. `calm` is behind words, where it hardly moves. */
@Composable
internal fun BoxScope.Pond(calm: Boolean) {
    if (!Set.pond) return
    val still = LocalStill.current
    val c = ink
    Painted(
        "pond.frag", Modifier.matchParentSize(), smaller = 3f, every = if (still) 0 else if (Water.busy) 33 else if (calm) 400 else 80,
        tune = { t ->
            set("u_time", 40f + t)
            set("u_shore", 0f)
            set("u_right", 0f)
            set("u_dark", if (c.dark) 1f else 0f)
            set("u_life", if (calm) 0f else 1f)
            val now = SystemClock.uptimeMillis()
            val f = FloatArray(24)
            for (i in 0 until 6) {
                val r = Water.rings.getOrNull(i)?.takeIf { !still && now - it.at < Water.LASTS }
                f[i * 4] = (r?.x ?: 0f) * size.width
                f[i * 4 + 1] = (r?.y ?: 0f) * size.height
                f[i * 4 + 2] = if (r == null) -1f else (now - r.at) / 1000f
                f[i * 4 + 3] = r?.strong ?: 0f
            }
            set("u_rings", *f)
        },
    ) {
        // without shaders: the sky in the water, and a few pads
        drawRect(Brush.verticalGradient(if (c.dark) listOf(Color(0xFF333333), Color(0xFF161616)) else listOf(Color(0xFFE7E7E7), Color(0xFFCBCBCB))))
        val d = density
        for ((x, y, r) in listOf(Triple(122f, 86f, 82f), Triple(262f, 48f, 58f), Triple(34f, 146f, 60f), Triple(226f, 118f, 34f), Triple(118f, 178f, 22f))) {
            val w = r * 0.62f * d
            drawOval(if (c.dark) Color(0xFF3A3A3A) else Color(0xFF8E8E8E), Offset(size.width - x * 0.62f * d - w, size.height - y * 0.62f * d - w * 0.4f), Size(2 * w, 0.8f * w))
        }
    }
    Box(Modifier.matchParentSize().background(c.bg.copy(alpha = if (calm) 0.8f else if (c.dark) 0.46f else 0.5f)))
}

// ── the phone's own lock ────────────────────────────────────────────────────

/** Chat opened with a finger, a face or the phone's code. It shuts a minute after you leave Tubcal. */
internal object Door {
    var open by mutableStateOf(false)
    var shown = 0

    /** The phone has a lock of its own to ask with. */
    val can get() = Core.app.getSystemService(KeyguardManager::class.java).isDeviceSecure

    fun ask(title: String, then: () -> Unit) {
        val a = Window.activity ?: return
        if (!can) return then()
        val b = BiometricPrompt.Builder(a).setTitle(title).setConfirmationRequired(false)
        if (Build.VERSION.SDK_INT >= 30) b.setAllowedAuthenticators(BiometricManager.Authenticators.BIOMETRIC_WEAK or BiometricManager.Authenticators.DEVICE_CREDENTIAL)
        else @Suppress("DEPRECATION") b.setDeviceCredentialAllowed(true)
        b.build().authenticate(CancellationSignal(), a.mainExecutor, object : BiometricPrompt.AuthenticationCallback() {
            override fun onAuthenticationSucceeded(r: BiometricPrompt.AuthenticationResult?) = then()
        })
    }

    private fun knock() = ask("Open Chat") { open = true }

    @Composable
    fun Page() = Box(Modifier.fillMaxSize()) {
        Pond(false)
        LaunchedEffect(Core.shown) { if (Core.shown) knock() }
        Column(Modifier.align(Alignment.Center).padding(36.dp), Arrangement.spacedBy(16.dp), Alignment.CenterHorizontally) {
            Glyph(R.drawable.ic_lock, 26.dp, ink.ink2)
            Text("Chat is locked", style = Type.h2, textAlign = TextAlign.Center)
            Button("Open it", kind = Kind.Paper) { knock() }
        }
    }
}

internal fun ComponentRegistry.Builder.chat() = add(Drawn.Factory).add(Drawn.Key)

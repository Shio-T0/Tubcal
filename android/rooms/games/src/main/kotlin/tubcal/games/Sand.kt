package tubcal.games

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioTrack
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.unit.dp
import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.exp
import kotlin.math.sin
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import tubcal.core.Core
import tubcal.core.io
import tubcal.ui.LocalStill
import tubcal.ui.Painted
import tubcal.ui.Tune
import tubcal.ui.ink
import tubcal.ui.paper

/** A picture among the module's assets. They're few and small, so they stay. */
internal object Art {
    private val kept = HashMap<String, Bitmap>()

    fun of(name: String, w: Int = 0, h: Int = w): Bitmap = synchronized(kept) {
        kept.getOrPut("$name $w $h") {
            val b = Core.app.assets.open(name).use { BitmapFactory.decodeStream(it)!! }
            if (w == 0) b else halved(b, w, h)
        }
    }

    /** Made smaller a half at a time, which is soft where a single step would be ragged. */
    private fun halved(from: Bitmap, w: Int, h: Int): Bitmap {
        var b = from
        while (b.width >= w * 2 && b.height >= h * 2) b = Bitmap.createScaledBitmap(b, b.width / 2, b.height / 2, true)
        return Bitmap.createScaledBitmap(b, w, h, true)
    }
}

/**
 * The garden the games are played in (the desktop's garden.frag): raked sand, whose
 * lines go round the board and the stones. A move sends a slow wave through it.
 */
internal object Sand {
    private class Ring(val x: Float, val y: Float, val strength: Float, var at: Float = -1f)

    /** The board on the page, frame and all, in dp. */
    var board by mutableStateOf(Rect.Zero)
    private val rings = ArrayDeque<Ring>()
    private var passing by mutableIntStateOf(0)

    fun wave(x: Float, y: Float, strength: Float) {
        if (rings.size == 6) rings.removeFirst()
        rings += Ring(x, y, strength)
        passing++
    }

    /** What the shader says in GLSL's words and Android's says otherwise: how a picture is read. */
    private fun words(s: String) = s.replace("uniform sampler2D u_leaves;", "uniform shader u_leaves;\nuniform shader u_leaves2;\nvec2 plain_(half4 c) { return vec2(c.r / max(c.a, 0.004), c.a); }")
        .replace(Regex("uniform sampler2D (u_stone\\d);"), "uniform shader $1;")
        .replace(Regex("texture\\((u_stone\\d), uv\\)\\.rg"), "plain_($1.eval(uv * 256.0))")
        .replace("textureLod(u_leaves, clamp(uv, 0.0, 1.0), soft).r", "(soft < 3.0 ? u_leaves.eval(clamp(uv, 0.0, 1.0) * 128.0).r : u_leaves2.eval(clamp(uv, 0.0, 1.0) * 54.0).r)")

    /** How high each stone is for its width, as they were painted. */
    private val tall = floatArrayOf(259f / 520, 520f / 426, 318f / 520)

    /** Where the stones stand (the desktop's garden.rs): low on the right, or on the sand a board leaves. */
    private fun stones(w: Float, h: Float, b: Rect): FloatArray {
        if (b.width > 1f) {
            val left = b.left
            if (left > 150f) {
                val s = (left * 0.24f).coerceIn(34f, 74f)
                val low = floatArrayOf(left * 0.42f, h - s * tall[0] - 58f, s, 4f)
                val small = if (left > 210f) floatArrayOf(left * 0.42f + s * 1.62f, h - s * 0.30f - 40f, s * 0.36f, 2f) else FloatArray(4)
                return low + FloatArray(4) + small
            }
            return FloatArray(12)
        }
        val k = (w / 1200f).coerceIn(0.62f, 1.15f)
        return floatArrayOf(w - 250 * k, h - 74 * k, 104 * k, 5f, w - 118 * k, h - 158 * k, 62 * k, 4f, w - 398 * k, h - 40 * k, 34 * k, 3f)
    }

    private fun Tune.garden(t: Float, dark: Boolean, table: Boolean) {
        val b = if (table) board else Rect.Zero
        set("u_time", 11f + t)
        set("u_dark", if (dark) 1f else 0f)
        set("u_scale", 1.75f)
        set("u_board", b.center.x, b.center.y, b.width / 2, b.height / 2)
        set("u_stones", *stones(size.width, size.height, b))
        set("u_tall", *tall)
        val r = FloatArray(24) { if (it % 4 == 2) -1f else 0f }
        rings.forEachIndexed { i, g ->
            if (g.at < 0) g.at = t
            r[i * 4] = g.x
            r[i * 4 + 1] = g.y
            r[i * 4 + 2] = t - g.at
            r[i * 4 + 3] = g.strength
        }
        set("u_rings", *r)
    }

    /** The painted sand, and the shared paper over it, part see-through. */
    @Composable
    fun BoxScope.Garden(table: Boolean = false) {
        val c = ink
        if (!GameSet.garden) return Box(Modifier.fillMaxSize().paper())
        val still = LocalStill.current
        var quiet by remember { mutableStateOf(true) }
        LaunchedEffect(passing) {
            if (rings.isEmpty()) return@LaunchedEffect
            quiet = false
            delay(11_000)
            rings.clear()
            quiet = true
        }
        val pictures = remember {
            mapOf("u_stone0" to Art.of("stone-1.png", 256), "u_stone1" to Art.of("stone-2.png", 256), "u_stone2" to Art.of("stone-3.png", 256), "u_leaves" to Art.of("leaves.png", 128), "u_leaves2" to Art.of("leaves.png", 54))
        }
        Painted(
            "garden.frag", Modifier.fillMaxSize(), smaller = 1.5f, every = if (still) 0 else if (quiet) 160 else 33, words = ::words, pictures = pictures,
            tune = { garden(it, c.dark, table) }, otherwise = { raked(c.dark) },
        )
        // stronger under words than round a board
        Box(Modifier.fillMaxSize().background(c.bg.copy(alpha = (if (c.dark) 0.40f else 0.42f) + if (table) 0.04f else 0.14f)))
    }

    /** Before Android 13: the lines alone, and they don't move. */
    private fun DrawScope.raked(dark: Boolean) {
        val c = if (dark) androidx.compose.ui.graphics.Color(0xFF2B2B2C) else androidx.compose.ui.graphics.Color(0xFFDCD7CC)
        drawRect(c)
        val gap = 11.5.dp.toPx()
        val line = Path()
        var y = 0f
        while (y < size.height + gap) {
            var x = 0f
            line.moveTo(0f, y)
            while (x <= size.width) {
                x += 24.dp.toPx()
                line.lineTo(x, y - 10.dp.toPx() * sin(x / 310.dp.toPx() + 0.8f) - 5.dp.toPx() * sin(x / 127.dp.toPx() + y / 480.dp.toPx()))
            }
            y += gap
        }
        drawPath(line, androidx.compose.ui.graphics.Color.Black.copy(alpha = if (dark) 0.22f else 0.10f), style = Stroke(1.6.dp.toPx()))
    }
}

/** A piece put down on wood: a short, dull tap, made here (the desktop's sound.rs). */
internal object Wood {
    private const val RATE = 48_000
    private val made = HashMap<Float, AudioTrack>()

    private fun wood(strength: Float, t: Float): Float {
        val tau = (2 * PI).toFloat()
        var body = 0f
        for ((hz, loud, dies) in listOf(Triple(236f, 1f, 34f), Triple(412f, 0.62f, 52f), Triple(871f, 0.24f, 88f), Triple(1490f, 0.08f, 140f))) body += sin(tau * hz * (1 + 0.05f * strength) * t) * loud * exp(-t * dies)
        val g = sin(t * 9137.7f) * 43_758.547f
        val grain = (g - g.toInt()) * exp(-t * 420f) * 0.10f
        return (body * 0.5f + grain) * (t / 0.0018f).coerceAtMost(1f) * (0.10f + 0.09f * strength)
    }

    /** 0 is the softest, 1 a capture. What else plays goes on: it's only a tap. */
    fun tap(strength: Float) = Core.scope.launch {
        io {
            synchronized(made) {
                val t = made.getOrPut(strength) {
                    val n = RATE * 4 / 10
                    // a phone's loudspeaker has little below 400 Hz: a little louder than at a desk
                    val pcm = ShortArray(n) { (wood(strength, it / RATE.toFloat()) * 2.2f).coerceIn(-0.9f, 0.9f).times(32_767).toInt().toShort() }
                    AudioTrack.Builder().setAudioAttributes(AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_GAME).setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION).build())
                        .setAudioFormat(AudioFormat.Builder().setEncoding(AudioFormat.ENCODING_PCM_16BIT).setSampleRate(RATE).setChannelMask(AudioFormat.CHANNEL_OUT_MONO).build())
                        .setTransferMode(AudioTrack.MODE_STATIC).setBufferSizeInBytes(n * 2).build().apply { write(pcm, 0, n) }
                }
                if (t.playState == AudioTrack.PLAYSTATE_PLAYING) t.stop()
                t.reloadStaticData()
                t.play()
            }
        }
    }.let {}
}

internal fun near(a: Offset, b: Offset, by: Float) = abs(a.x - b.x) < by && abs(a.y - b.y) < by

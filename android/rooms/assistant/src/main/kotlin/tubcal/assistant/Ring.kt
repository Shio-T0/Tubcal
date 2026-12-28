// The ring: the desktop's own (desktop/modules/assistant/src/ring.frag), one brushed
// circle that opens to listen, thins as it thinks, and whose bristles and ink follow
// the voice. How it goes from one to the next is ring.rs's; how a voice is looked at
// is sound.rs's.
package tubcal.assistant

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Box
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.Dp
import kotlin.math.*
import tubcal.core.*
import tubcal.ui.*

internal const val BANDS = 24
private const val PAST = 40
internal const val RATE = 16_000

/** What the ring shows of a voice. */
internal class Look(val loud: Float, val bands: FloatArray, val past: FloatArray) {
    companion object {
        val quiet = Look(0f, FloatArray(BANDS), FloatArray(PAST))
    }
}

/** Loudness and pitch, fifty times a second, from sound at 16 kHz. */
internal class Eye {
    private val frame = 512
    private val hop = RATE / 50
    private var buf = FloatArray(0)
    private var loud = 0f
    private val bands = FloatArray(BANDS)
    private val past = FloatArray(PAST)
    private var odd = false
    private var top = 0f

    /** The latest, whole: it's read on another thread. */
    @Volatile
    var look = Look.quiet
        private set

    @Synchronized
    fun push(pcm: FloatArray) {
        buf += pcm
        var at = 0
        while (buf.size - at >= frame) {
            step(at)
            at += hop
        }
        if (at == 0) return
        buf = buf.copyOfRange(at, buf.size)
        look = Look(loud, bands.copyOf(), past.copyOf())
    }

    private fun step(at: Int) {
        var sum = 0f
        for (i in at + frame - hop until at + frame) sum += buf[i] * buf[i]
        val l = loudness(sqrt(sum / hop))
        // up at once, down slowly, as a brush is
        loud += (l - loud) * if (l > loud) 0.55f else 0.16f
        odd = !odd
        if (odd) {
            past.copyInto(past, 1, 0, PAST - 1)
            past[0] = loud
        } else past[0] = max(past[0], loud)
        val re = FloatArray(frame) { buf[at + it] * (0.5f - 0.5f * cos(2 * PI.toFloat() * it / frame)) }
        val im = FloatArray(frame)
        fft(re, im)
        // from 90 Hz to 6 kHz, each band a little higher than the last
        fun hz(b: Int) = 90f * (6000f / 90f).pow(b.toFloat() / BANDS)
        val now = FloatArray(BANDS) { b ->
            val from = floor(hz(b) * frame / RATE).toInt()
            val to = ceil(hz(b + 1) * frame / RATE).toInt().coerceAtLeast(from + 1).coerceAtMost(frame / 2)
            var e = 0f
            for (k in from until to) e = max(e, re[k] * re[k] + im[k] * im[k])
            // the high ones are always fainter
            sqrt(e) / frame * (1 + b * 0.22f)
        }
        top = max(now.max(), top * 0.985f).coerceAtLeast(2e-3f)
        for (i in 0 until BANDS) {
            val n = sqrt(now[i] / top) * loud
            bands[i] += (n - bands[i]) * if (n > bands[i]) 0.5f else 0.2f
        }
    }

    @Synchronized
    fun clear() {
        buf = FloatArray(0)
        loud = 0f
        bands.fill(0f)
        past.fill(0f)
        look = Look.quiet
    }

    companion object {
        /** From how strong the wave is to how loud it looks: speech sits around -20 dB. */
        fun loudness(rms: Float) = ((20 * log10(max(rms, 1e-6f)) + 52) / 44).coerceIn(0f, 1f)

        fun fft(re: FloatArray, im: FloatArray) {
            val n = re.size
            var j = 0
            for (i in 1 until n) {
                var bit = n shr 1
                while (j and bit != 0) {
                    j = j xor bit
                    bit = bit shr 1
                }
                j = j or bit
                if (i < j) {
                    re[i] = re[j].also { re[j] = re[i] }
                    im[i] = im[j].also { im[j] = im[i] }
                }
            }
            var len = 2
            while (len <= n) {
                val a = -2 * PI.toFloat() / len
                for (k in 0 until len / 2) {
                    val s = sin(a * k)
                    val c = cos(a * k)
                    var i = k
                    while (i < n) {
                        val q = i + len / 2
                        val x = re[q] * c - im[q] * s
                        val y = re[q] * s + im[q] * c
                        re[q] = re[i] - x
                        im[q] = im[i] - y
                        re[i] += x
                        im[i] += y
                        i += len
                    }
                }
                len = len shl 1
            }
        }
    }
}

/** What goes on: the computer's words for it. */
internal enum class Mode { Off, Listening, Hearing, Thinking, Speaking }

/** What goes on, each eased towards what it should be. */
private class Mood {
    var drawn = 0f
    var open = 0.06f
    var dry = 0.15f
    var think = 0f
    var speak = 0f
    var hear = 0f
    private var last = -1f

    fun tick(time: Float, mode: Mode, still: Boolean) {
        val dt = if (last < 0) 0f else (time - last).coerceIn(0f, 0.3f)
        last = time
        fun to(x: Float, goal: Float, slow: Float) = if (still || abs(x - goal) < 0.003f) goal else x + (goal - x) * (1 - exp(-dt / slow))
        val hears = mode == Mode.Listening || mode == Mode.Hearing
        fun on(b: Boolean) = if (b) 1f else 0f
        // open while there's somebody to listen to, nearly closed at rest
        open = to(open, if (hears) 0.17f else 0.055f, 0.35f)
        dry = to(dry, if (mode == Mode.Thinking) 0.4f else 0.12f, 0.5f)
        think = to(think, on(mode == Mode.Thinking), 0.3f)
        speak = to(speak, on(mode == Mode.Speaking), 0.18f)
        hear = to(hear, on(hears), 0.18f)
        drawn = if (still) 1f else (drawn + dt / 1.25f).coerceAtMost(1f)
    }
}

/** What AGSL says differently: no array is looked into by a worked-out number, no picture by a slope. */
private fun words(glsl: String): String {
    fun String.put(a: String, b: String): String {
        check(a in this) { "ring.frag has changed: $a" }
        return replace(a, b)
    }
    return glsl.put("uniform float u_scale;", "").put("u_scale", "(1.0 / u_dot)")
        .put("uniform float u_bands[24];", "uniform shader u_row;").put("uniform float u_past[40];", "").put("uniform sampler2D u_strokes;", "uniform shader u_strokes;\nuniform vec2 u_sheet;")
        .put("int i = int(floor(x));", "float i = floor(x);")
        .put("mix(u_bands[i], u_bands[min(i + 1, 23)], f)", "mix(u_row.eval(vec2(i + 0.5, 0.5)).r, u_row.eval(vec2(min(i + 1.0, 23.0) + 0.5, 0.5)).r, f)")
        .put("mix(u_past[i], u_past[i + 1], fract(x))", "mix(u_row.eval(vec2(i + 0.5, 0.5)).g, u_row.eval(vec2(i + 1.5, 0.5)).g, fract(x))")
        .put("textureGrad(u_strokes, at, dx, dy).rg", "u_strokes.eval(at * u_sheet).rg")
        .put("color = vec4(u_ink, k);", "o_color = vec4(u_ink * k, k);")
}

/** The two strokes, the wet one in red and the dry one in green, about as large as they're drawn. */
private suspend fun strokes(w: Int, h: Int): Bitmap = io {
    val from = Core.app.assets.open("strokes.png").use { BitmapFactory.decodeStream(it, null, BitmapFactory.Options().apply { inPremultiplied = false }) }!!
    val px = IntArray(from.width * from.height)
    from.getPixels(px, 0, from.width, 0, 0, from.width, from.height)
    val (fw, fh) = from.width to from.height
    from.recycle()
    val out = IntArray(w * h)
    for (y in 0 until h) for (x in 0 until w) {
        var wet = 0
        var dry = 0
        var n = 0
        for (v in y * fh / h until max((y + 1) * fh / h, y * fh / h + 1)) for (u in x * fw / w until max((x + 1) * fw / w, x * fw / w + 1)) {
            val p = px[v * fw + u]
            wet += p shr 16 and 255
            dry += p ushr 24
            n++
        }
        out[y * w + x] = (255 shl 24) or (wet / n shl 16) or (dry / n shl 8)
    }
    Bitmap.createBitmap(out, w, h, Bitmap.Config.ARGB_8888)
}

/** Each number is known as it's painted: `look` is asked then. `round`: how big it is, half across. */
@Composable
internal fun Ring(round: Dp, mode: Mode, modifier: Modifier = Modifier, look: () -> Look = { Look.quiet }) {
    val c = ink
    val still = LocalStill.current
    val dense = LocalDensity.current.density
    val sheet by produceState<Bitmap?>(null, round, dense) {
        val r = round.value * dense
        value = strokes((2 * PI * r * 1.2).toInt().coerceIn(64, 2048), (r * 0.36f).toInt().coerceIn(16, 304))
    }
    val b = sheet ?: return Box(modifier)
    val mood = remember { Mood() }
    val row = remember { IntArray(64) }
    key(b) {
        Painted(
            "ring.frag", modifier, smaller = 1f,
            every = when {
                still -> 0
                mode != Mode.Off -> 16
                else -> 33
            },
            words = ::words, pictures = mapOf("u_strokes" to b),
            tune = { t ->
                mood.tick(t, mode, still)
                val quiet = mood.speak < 0.01f && mood.hear < 0.01f
                val l = if (quiet || still) Look.quiet else look()
                // it breathes: a little, in nine seconds
                val breath = if (still) 0f else sin(t * 2 * PI.toFloat() / 9) * 0.008f
                set("u_sheet", b.width.toFloat(), b.height.toFloat())
                set("u_ring", size.width / 2, size.height / 2, round.value * (1 + breath + 0.035f * l.loud * mood.speak))
                set("u_ink", c.ink.red, c.ink.green, c.ink.blue)
                set("u_time", if (still) 0f else t % 3600)
                // a stroke starts fast and is slowed down at its end
                set("u_drawn", 1 - (1 - mood.drawn).pow(2.4f))
                set("u_open", mood.open)
                set("u_dry", mood.dry)
                set("u_think", mood.think)
                set("u_speak", mood.speak)
                set("u_hear", mood.hear)
                set("u_loud", l.loud)
                set("u_step", 0f)
                for (i in 0 until 64) {
                    val r = (l.bands.getOrElse(i) { 0f } * 255).toInt().coerceIn(0, 255)
                    val g = (l.past.getOrElse(i) { 0f } * 255).toInt().coerceIn(0, 255)
                    row[i] = (255 shl 24) or (r shl 16) or (g shl 8)
                }
                row("u_row", Bitmap.createBitmap(row, 64, 1, Bitmap.Config.ARGB_8888))
            },
            otherwise = { plain(round, mode, c.ink) },
        )
    }
}

/** Android 12 and before: a plain brush, open or closed. */
private fun DrawScope.plain(round: Dp, mode: Mode, ink: Color) {
    val r = round.toPx()
    val gap = if (mode == Mode.Listening || mode == Mode.Hearing) 60f else 20f
    val faint = if (mode == Mode.Thinking) 0.5f else 1f
    drawArc(ink.copy(alpha = faint), 132f, 360f - gap, false, Offset(center.x - r, center.y - r), Size(r * 2, r * 2), style = Stroke(r * 0.17f, cap = StrokeCap.Round))
}

package tubcal.pages

import androidx.compose.foundation.layout.Spacer
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.unit.dp
import java.time.LocalDateTime
import kotlin.math.PI
import kotlin.math.cos
import kotlin.math.sin
import tubcal.ui.ink

/**
 * Hills in mist, in washes of ink, with the sun or the moon where it stands at this
 * hour. The ridges are the day's own: tomorrow has others. It moves only as you scroll.
 */
@Composable
fun Hills(modifier: Modifier = Modifier, scroll: () -> Float = { 0f }) {
    val c = ink
    val now = remember { LocalDateTime.now() }
    val seed = remember { now.dayOfYear * 7.31f + now.year }
    // the ridges are drawn once and moved: working them out again at every step of a scroll cost more than the rest of the page
    Spacer(modifier.clipToBounds().graphicsLayer { compositingStrategy = CompositingStrategy.Offscreen }.drawWithCache {
        val hour = now.hour + now.minute / 60f
        val sun = hour in 5.5f..19.5f
        // from one edge to the other between rising and setting
        val part = if (sun) (hour - 5.5f) / 14f else ((hour + 24f - 19.5f) % 24f) / 10f
        val at = Offset(size.width * (0.1f + 0.8f * part), size.height * (0.62f - 0.42f * sin(part * PI.toFloat())))
        val r = if (sun) 21.dp.toPx() else 17.dp.toPx()
        val disc = lerp(c.bg, if (sun) c.shu else c.ink, if (sun) 0.62f else 0.5f)
        val glow = Brush.radialGradient(listOf(disc.copy(alpha = 0.22f), Color.Transparent), at, r * 4.2f)
        // the moon is as full as it really is
        val days = (now.toLocalDate().toEpochDay() - 10962.0 + 0.24) % 29.530588
        val lit = (days / 29.530588).toFloat()
        val off = 2f * r * (1f - kotlin.math.abs(2f * lit - 1f)).coerceIn(0.12f, 1f)
        val dark = if (!sun && (lit < 0.46f || lit > 0.54f)) at + Offset(if (lit < 0.5f) -off else off, -r * 0.08f) else null
        val far = 5
        val ridges = List(far) { i ->
            val base = size.height * (0.52f + 0.13f * i)
            val tall = size.height * (0.17f - 0.018f * i)
            val p = Path()
            val steps = 72
            for (k in 0..steps) {
                val u = k / steps.toFloat()
                val a = u * (2.2f + i * 0.55f) + seed * (i + 1) * 0.37f
                val h = 0.55f * sin(a * 1.7f) + 0.27f * sin(a * 3.9f + i) + 0.12f * sin(a * 9.1f + 2 * i) + 0.05f * cos(a * 21f)
                val yy = base - tall * h
                if (k == 0) p.moveTo(0f, yy) else p.lineTo(size.width * u, yy)
            }
            p.lineTo(size.width, size.height)
            p.lineTo(0f, size.height)
            p.close()
            val wash = lerp(c.bg, c.ink, (if (c.dark) 0.055f else 0.075f) + 0.055f * i)
            // darkest along the ridge, gone in the mist at its foot
            p to Brush.verticalGradient(0f to wash, 1f to lerp(wash, c.bg, 0.82f), startY = base - tall, endY = base + size.height * 0.3f)
        }
        // into the page, grain and all
        val foot = Brush.verticalGradient(0.66f to Color.Black, 1f to Color.Transparent)
        onDrawBehind {
            val s = scroll()
            translate(top = s * 0.35f) {
                drawCircle(glow, r * 4.2f, at)
                drawCircle(disc, r, at)
                if (dark != null) drawCircle(c.bg, r * 1.02f, dark)
            }
            ridges.forEachIndexed { i, (p, wash) -> translate(top = s * (0.3f - 0.22f * i / (far - 1f))) { drawPath(p, wash) } }
            drawRect(foot, blendMode = BlendMode.DstIn)
        }
    })
}

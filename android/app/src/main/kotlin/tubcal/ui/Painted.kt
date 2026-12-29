package tubcal.ui

import android.graphics.Bitmap
import android.graphics.BitmapShader
import android.graphics.RuntimeShader
import android.graphics.Shader
import android.os.Build
import android.util.Log
import androidx.annotation.RequiresApi
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Box
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameMillis
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.ShaderBrush
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.layout.layout
import androidx.compose.ui.unit.Constraints
import kotlin.math.ceil
import kotlinx.coroutines.delay
import tubcal.core.Core

/** What a shader is told before it paints. */
class Tune internal constructor(private val shader: Any, val size: Size) {
    @RequiresApi(33)
    private fun it() = shader as RuntimeShader
    fun set(name: String, vararg v: Float) {
        if (Build.VERSION.SDK_INT >= 33) it().setFloatUniform(name, v)
    }

    /** Numbers as a row of pixels, 0 to 1 each: these shaders can't look into an array by a number they worked out. */
    fun row(name: String, b: Bitmap) {
        if (Build.VERSION.SDK_INT >= 33) it().setInputBuffer(name, BitmapShader(b, Shader.TileMode.CLAMP, Shader.TileMode.CLAMP).apply { filterMode = BitmapShader.FILTER_MODE_NEAREST })
    }
}

/**
 * One of the desktop's painted grounds: its shader (a .frag among the module's assets)
 * read as Android's kind, which it's near enough to. Lengths in it are dp, as they're
 * the interface's pixels there. It's painted `smaller` and stretched, since it's all soft
 * shapes, and again every `every` milliseconds; 0 paints it once. `pace` is how fast its time goes by.
 *
 * Android 12 and before has no such shaders: `otherwise` draws something quiet instead.
 *
 * `words` puts right what else is written differently, and `pictures` are what the shader
 * reads from (each a `uniform shader`, asked in the picture's own pixels).
 */
@Composable
fun Painted(
    asset: String, modifier: Modifier = Modifier, smaller: Float = 2.5f, every: Int = 40, pace: () -> Float = { 1f }, words: (String) -> String = { it }, pictures: Map<String, Bitmap> = emptyMap(),
    tune: Tune.(seconds: Float) -> Unit, otherwise: DrawScope.() -> Unit = {},
) {
    val shader = remember(asset) { if (Build.VERSION.SDK_INT >= 33) agsl(asset, words, pictures) else null }
    if (shader == null || Build.VERSION.SDK_INT < 33) return Canvas(modifier.clipToBounds()) { otherwise() }
    var time by remember { mutableFloatStateOf(0f) }
    LaunchedEffect(every) {
        var last = withFrameMillis { it }
        while (every > 0) {
            // seldom painted, it needn't be asked at every frame either
            if (every > 60) delay(every - 12L)
            withFrameMillis {
                if (it - last >= every - 12) {
                    // a gap (the app was away) isn't made up for
                    time += (it - last).coerceAtMost(200L.coerceAtLeast(every * 2L)) / 1000f * pace()
                    last = it
                }
            }
        }
    }
    val brush = remember(shader) { ShaderBrush(shader) }
    Box(modifier.clipToBounds()) {
        Canvas(Modifier.layout { m, c ->
            val p = m.measure(Constraints.fixed(ceil(c.maxWidth / smaller).toInt(), ceil(c.maxHeight / smaller).toInt()))
            layout(c.maxWidth, c.maxHeight) {
                p.placeWithLayer(0, 0) {
                    scaleX = smaller
                    scaleY = smaller
                    transformOrigin = TransformOrigin(0f, 0f)
                    compositingStrategy = CompositingStrategy.Offscreen
                }
            }
        }) {
            val dp = smaller / density
            shader.setFloatUniform("u_dot", dp)
            val whole = Size(size.width * dp, size.height * dp)
            shader.setFloatUniform("u_size", whole.width, whole.height)
            Tune(shader, whole).tune(time)
            drawRect(brush)
        }
    }
}

/** The desktop's GLSL as AGSL: only the way in and the way out are written differently. */
@RequiresApi(33)
private fun agsl(asset: String, words: (String) -> String, pictures: Map<String, Bitmap>): RuntimeShader? = try {
    val glsl = words(Core.app.assets.open(asset).bufferedReader().use { it.readText() })
    RuntimeShader(
        glsl.replace(Regex("(?m)^(in|out) +vec\\d +\\w+;.*$"), "").replace(Regex("(?m)^#version.*$"), "")
            .replace(Regex("void +main *\\( *\\) *\\{"), "uniform float u_dot;\nhalf4 main(float2 at_) {\n    vec2 v_at = at_ * u_dot / u_size;")
            .replace("gl_FragCoord.xy", "at_").replace(Regex("o_color *= *(.*);"), "return half4($1);"),
    ).apply {
        pictures.forEach { (name, b) -> setInputShader(name, BitmapShader(b, Shader.TileMode.CLAMP, Shader.TileMode.CLAMP).apply { filterMode = BitmapShader.FILTER_MODE_LINEAR }) }
    }
} catch (e: Exception) {
    Log.e("tubcal", "$asset couldn't be used", e)
    null
}

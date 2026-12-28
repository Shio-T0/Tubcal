// The look, as on the desktop (desktop/core/ui/theme.slint): monochrome and warm,
// charcoal and bone in the evening, washi paper and charcoal by day. Greys in small
// steps make the depth, and one inverted tone, "paper", is what you press first.
// Colour is kept for meaning: vermilion for live and new, sage for done, a cool
// mist for what's scheduled.
package tubcal.ui

import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.FiniteAnimationSpec
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.tween
import androidx.compose.foundation.LocalIndication
import androidx.compose.foundation.text.selection.LocalTextSelectionColors
import androidx.compose.foundation.text.selection.TextSelectionColors
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.LocalTextStyle
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.ExperimentalTextApi
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontVariation
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.intl.LocaleList
import androidx.compose.ui.text.style.LineBreak
import androidx.compose.ui.text.style.LineHeightStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import tubcal.R

@Immutable
class Ink(
    val dark: Boolean,
    // surfaces, darkest to lightest in the evening (and the other way by day)
    val side: Color,
    val bg: Color,
    val surface: Color,
    val panel: Color,
    val panel2: Color,
    val raised: Color,
    val sunken: Color,
    val press: Color,
    val rule: Color,
    val ruleStrong: Color,
    // ink, strongest to faintest
    val ink: Color,
    val ink2: Color,
    val ink3: Color,
    val ink4: Color,
    // paper: the inverted tone
    val paper: Color,
    val paper2: Color,
    val paperInk: Color,
    val paperInk2: Color,
    val paperRule: Color,
    val soft: Color,
    // colour, for meaning only
    val shu: Color,
    val shuSoft: Color,
    val moss: Color,
    val mossSoft: Color,
    val mist: Color,
    val mistSoft: Color,
    val gold: Color,
    val shadow: Color,
    val grain: Color,
    val grainAmount: Float,
)

val Evening = Ink(
    dark = true,
    side = Color(0xFF18191B), bg = Color(0xFF1D1E21), surface = Color(0xFF222326), panel = Color(0xFF26282B),
    panel2 = Color(0xFF2D2F33), raised = Color(0xFF303237), sunken = Color(0xFF161719), press = Color(0x16FFFFFF),
    rule = Color(0xFF2F3134), ruleStrong = Color(0xFF3F4246),
    ink = Color(0xFFEBE7DF), ink2 = Color(0xFFAAA69E), ink3 = Color(0xFF8A867E), ink4 = Color(0xFF5F5D57),
    paper = Color(0xFFE6E1D7), paper2 = Color(0xFFD8D2C6), paperInk = Color(0xFF1D1E21), paperInk2 = Color(0xFF5F5B54), paperRule = Color(0xFFC9C2B4),
    soft = Color(0x17EBE7DF),
    shu = Color(0xFFD28A72), shuSoft = Color(0x24D28A72), moss = Color(0xFF9FA98C), mossSoft = Color(0x229FA98C),
    mist = Color(0xFF93A0AE), mistSoft = Color(0x2293A0AE), gold = Color(0xFFC6A873), shadow = Color(0x70000000),
    grain = Color(0xFFFFFFFF), grainAmount = 0.16f,
)

val Day = Ink(
    dark = false,
    side = Color(0xFFE6E1D8), bg = Color(0xFFEEEAE2), surface = Color(0xFFF3F0EA), panel = Color(0xFFF7F5F0),
    panel2 = Color(0xFFFBFAF7), raised = Color(0xFFFDFCFA), sunken = Color(0xFFE2DCD1), press = Color(0x142A2B2E),
    rule = Color(0xFFDCD5C9), ruleStrong = Color(0xFFC8C0B2),
    ink = Color(0xFF222326), ink2 = Color(0xFF5C5953), ink3 = Color(0xFF7D786F), ink4 = Color(0xFFABA69B),
    paper = Color(0xFF26282B), paper2 = Color(0xFF303236), paperInk = Color(0xFFEEEAE2), paperInk2 = Color(0xFFA9A59D), paperRule = Color(0xFF3C3E43),
    soft = Color(0x1226282B),
    shu = Color(0xFFAD563D), shuSoft = Color(0x17AD563D), moss = Color(0xFF66704F), mossSoft = Color(0x1766704F),
    mist = Color(0xFF566577), mistSoft = Color(0x17566577), gold = Color(0xFF8C6D37), shadow = Color(0x1C3A3020),
    grain = Color(0xFF3A3226), grainAmount = 0.24f,
)

/** The theatre is dark whatever the rest is. */
object Stage {
    val back = Color(0xFF0E0F10)
    val panel = Color(0xFF17181B)
    val raised = Color(0xFF202125)
    val rule = Color(0xFF2A2B2F)
    val ink = Color(0xFFEBE6DB)
    val ink2 = Color(0xFFA29D92)
    val ink3 = Color(0xFF938E85)
    val shu = Color(0xFFD9795D)
}

val LocalInk = staticCompositionLocalOf { Evening }

/** No motion at all: the phone's own switch, or Settings'. */
val LocalStill = staticCompositionLocalOf { false }

/** The colours, from anywhere: `ink.panel`. */
val ink: Ink
    @Composable @ReadOnlyComposable get() = LocalInk.current

// ── type ────────────────────────────────────────────────────────────────────

@OptIn(ExperimentalTextApi::class)
private fun cut(res: Int, w: Int, style: FontStyle = FontStyle.Normal, vararg more: FontVariation.Setting) =
    Font(res, FontWeight(w), style, variationSettings = FontVariation.Settings(FontVariation.weight(w), *more))

object Face {
    /** The rooms' own words. */
    val display = FontFamily(Font(R.font.gilda))

    /** Titles, and what's read at length. */
    val serif = FontFamily(
        listOf(400, 500, 600).map { cut(R.font.source_serif, it) } + listOf(400, 600).map { cut(R.font.source_serif_i, it, FontStyle.Italic) },
    )
    val sans = FontFamily(
        listOf(400, 500, 600, 700).map { cut(R.font.source_sans, it) } + listOf(400, 600).map { cut(R.font.source_sans_i, it, FontStyle.Italic) },
    )
    val mono = FontFamily.Monospace

    /** A title that's Japanese, Chinese or Korean is set in the phone's own serif: ours have no such letters. */
    fun serifOf(text: String) = if (cjk(text)) FontFamily.Serif else serif
    fun displayOf(text: String) = if (cjk(text)) FontFamily.Serif else display

    fun cjk(text: String) = text.any { it in '\u2E80'..'\u9FFF' || it in '\uAC00'..'\uD7AF' || it in '\uF900'..'\uFAFF' || it in '\uFF00'..'\uFFEF' }
    val japanese = LocaleList("ja")
}

private val whole = LineHeightStyle(LineHeightStyle.Alignment.Center, LineHeightStyle.Trim.None)

object Type {
    private val base = TextStyle(fontFamily = Face.sans, lineHeightStyle = whole)
    val kicker = base.copy(fontSize = 11.sp, fontWeight = FontWeight.W600, letterSpacing = 0.14.em, lineHeight = 15.sp)
    val tiny = base.copy(fontSize = 12.sp, lineHeight = 16.sp)
    val small = base.copy(fontSize = 13.5.sp, lineHeight = 19.sp)
    val body = base.copy(fontSize = 15.5.sp, lineHeight = 22.sp)
    val strong = body.copy(fontWeight = FontWeight.W600)
    val lead = base.copy(fontSize = 17.sp, lineHeight = 25.sp)

    /** A thing's title in a list, and over its page. */
    val title = base.copy(fontFamily = Face.serif, fontSize = 17.sp, lineHeight = 23.sp, fontWeight = FontWeight.W500, lineBreak = LineBreak.Heading)
    val name = base.copy(fontFamily = Face.serif, fontSize = 25.sp, lineHeight = 31.sp, fontWeight = FontWeight.W500, lineBreak = LineBreak.Heading)

    /** The room's own headings. */
    val h3 = base.copy(fontFamily = Face.display, fontSize = 21.sp, lineHeight = 27.sp)
    val h2 = base.copy(fontFamily = Face.display, fontSize = 27.sp, lineHeight = 33.sp)
    val h1 = base.copy(fontFamily = Face.display, fontSize = 36.sp, lineHeight = 42.sp)
    val figure = base.copy(fontFamily = Face.display, fontSize = 30.sp, lineHeight = 34.sp)

    /** What's read at length. */
    val reading = base.copy(fontFamily = Face.serif, fontSize = 18.sp, lineHeight = 29.sp, lineBreak = LineBreak.Paragraph)
    val caps = base.copy(fontSize = 12.5.sp, lineHeight = 16.sp, fontWeight = FontWeight.W700, letterSpacing = 0.12.em)
}

// ── measures ────────────────────────────────────────────────────────────────

object Gap {
    val xs = 4.dp
    val s = 8.dp
    val m = 12.dp
    val l = 16.dp
    val xl = 24.dp
    val xxl = 32.dp
    val huge = 48.dp

    /** From the screen's edge to the words. */
    val edge = 20.dp
}

object Round {
    val s = 6.dp
    val m = 10.dp
    val l = 16.dp
    val sheet = 26.dp
}

// ── motion: unhurried ───────────────────────────────────────────────────────

object Calm {
    val ease = CubicBezierEasing(0.2f, 0f, 0f, 1f)
    val leave = CubicBezierEasing(0.4f, 0f, 1f, 1f)
    const val QUICK = 140
    const val EASY = 260
    const val SLOW = 420

    @Composable
    @ReadOnlyComposable
    fun <T> quick(): FiniteAnimationSpec<T> = if (LocalStill.current) snap() else tween(QUICK, easing = ease)

    @Composable
    @ReadOnlyComposable
    fun <T> easy(): FiniteAnimationSpec<T> = if (LocalStill.current) snap() else tween(EASY, easing = ease)

    @Composable
    @ReadOnlyComposable
    fun <T> slow(): FiniteAnimationSpec<T> = if (LocalStill.current) snap() else tween(SLOW, easing = ease)
}

@Composable
fun TubcalTheme(dark: Boolean, still: Boolean, content: @Composable () -> Unit) {
    val c = if (dark) Evening else Day
    val scheme = (if (dark) darkColorScheme() else lightColorScheme()).copy(
        primary = c.paper, onPrimary = c.paperInk, secondary = c.ink2, tertiary = c.shu,
        background = c.bg, onBackground = c.ink, surface = c.bg, onSurface = c.ink, onSurfaceVariant = c.ink2,
        surfaceContainer = c.panel, surfaceContainerHigh = c.raised, surfaceContainerLow = c.surface, surfaceVariant = c.panel,
        outline = c.ruleStrong, outlineVariant = c.rule, error = c.shu,
    )
    MaterialTheme(colorScheme = scheme) {
        CompositionLocalProvider(
            LocalInk provides c,
            LocalStill provides still,
            LocalContentColor provides c.ink,
            LocalTextStyle provides Type.body,
            LocalTextSelectionColors provides TextSelectionColors(c.shu, c.shu.copy(alpha = 0.28f)),
            LocalIndication provides PressInk(c.press),
            content = content,
        )
    }
}

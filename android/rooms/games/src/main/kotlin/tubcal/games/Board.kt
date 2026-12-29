package tubcal.games

import android.view.accessibility.AccessibilityManager
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.VectorConverter
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.systemGestureExclusion
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.Matrix
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.graphics.vector.PathParser
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.PointerEventTimeoutCancellationException
import androidx.compose.ui.input.pointer.changedToUp
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChanged
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlin.math.roundToInt
import kotlinx.coroutines.launch
import tubcal.ui.Ink
import tubcal.ui.LocalStill
import tubcal.ui.Round
import tubcal.ui.Type
import tubcal.ui.ink
import tubcal.ui.press

/** Bone and ink wash, a step apart from the page in both moods (the desktop's board.slint). */
internal class Grain(dark: Boolean) {
    val light = if (dark) Color(0xFF4A4C50) else Color(0xFFF1ECE1)
    val deep = if (dark) Color(0xFF36383C) else Color(0xFFD5CDBF)
    val frame = if (dark) Color(0xFF2A2C2F) else Color(0xFFE6DFD2)
    val edge = if (dark) Color(0xFF1A1B1D) else Color(0xFFB9B0A0)
    val line = if (dark) Color(0xFF4E5055) else Color(0xFFC4BBAB)
    val words = if (dark) Color(0xFF8A867D) else Color(0xFF857D70)
    val last = if (dark) Color(0x26D8CFAE) else Color(0x268A7640)
    val mark = if (dark) Color(0xFFF3EEE2) else Color(0xFF2B2A27)
    val red = if (dark) Color(0x94B9554A) else Color(0x80B8483A)
    val arrow = if (dark) Color(0xC4D29B45) else Color(0xC0CF8B28)
    val best = if (dark) Color(0xCC7FAC56) else Color(0xCC6D9A45)
    val stain = if (dark) Color.Black else Color(0xFF6D5F48)
    val veins = if (dark) 0.20f else 0.15f

    companion object {
        private val both = Grain(true) to Grain(false)
        fun of(c: Ink) = if (c.dark) both.first else both.second
    }
}

private val names = listOf("pawn", "knight", "bishop", "rook", "queen", "king")

internal object Pieces {
    private val kept = HashMap<String, ImageBitmap>()
    fun of(role: Int, white: Boolean, dark: Boolean): ImageBitmap {
        val n = "${if (dark) "night" else "day"}-${if (white) "white" else "black"}-${names[(role - 1).coerceIn(0, 5)]}"
        return synchronized(kept) { kept.getOrPut(n) { Art.of("pieces/$n.webp").asImageBitmap() } }
    }
}

/** What a look back makes of a move, by number: a sign, its colour and its name (the desktop's signs.slint). */
internal object Verdicts {
    private val files = listOf("brilliant", "great", "best", "excellent", "good", "book", "inaccuracy", "mistake", "miss", "blunder", "forced")
    val colours = listOf(0xFF2FA698, 0xFF6A8FB4, 0xFF7BA552, 0xFF7BA552, 0xFF8BA676, 0xFFB0906D, 0xFFD9AC3C, 0xFFD98A4A, 0xFFD97568, 0xFFC94A3B, 0xFF8A9A86).map { Color(it) }
    val names = listOf("brilliant", "a great move", "the best move", "excellent", "good", "in the book", "an inaccuracy", "a mistake", "a missed chance", "a blunder", "the only move")
    private val kept = HashMap<Int, ImageBitmap>()
    fun of(kind: Int): ImageBitmap = synchronized(kept) { kept.getOrPut(kind) { Art.of("signs/${files[(kind - 1).coerceIn(0, 10)]}.webp").asImageBitmap() } }
}

private val cross by lazy { Art.of("signs/cross.webp").asImageBitmap() }
private val veins by lazy { Art.of("wood.png").asImageBitmap() }

internal fun DrawScope.put(b: ImageBitmap, at: Offset, size: Float, alpha: Float = 1f) =
    drawImage(b, dstOffset = IntOffset(at.x.roundToInt(), at.y.roundToInt()), dstSize = IntSize(size.roundToInt(), size.roundToInt()), alpha = alpha, filterQuality = FilterQuality.Medium)

private fun DrawScope.squares(g: Grain, cell: Float) {
    drawRect(g.light, size = Size(cell * 8, cell * 8))
    for (i in 0 until 64) if ((i / 8 + i) % 2 == 1) drawRect(g.deep, Offset(i % 8 * cell, i / 8 * cell), Size(cell, cell))
}

/** A piece by itself, beside a name. */
@Composable
internal fun Token(role: Int, white: Boolean, size: Dp, modifier: Modifier = Modifier) = Image(Pieces.of(role, white, ink.dark), null, modifier.size(size), filterQuality = FilterQuality.Medium)

@Composable
internal fun Sign(kind: Int, size: Dp, modifier: Modifier = Modifier) = Image(Verdicts.of(kind), null, modifier.size(size), filterQuality = FilterQuality.Medium)

/** A position at a glance. */
@Composable
internal fun MiniBoard(men: List<Man>, flipped: Boolean, size: Dp, modifier: Modifier = Modifier) {
    val dark = ink.dark
    val g = Grain.of(ink)
    Canvas(modifier.size(size).background(g.frame, RoundedCornerShape(3.dp)).border(1.dp, g.edge.copy(alpha = 0.5f), RoundedCornerShape(3.dp)).padding(4.dp)) {
        val cell = this.size.width / 8
        squares(g, cell)
        for (m in men) if (!m.gone) {
            val at = Offset((if (flipped) 7 - m.file else m.file) * cell, (if (flipped) m.rank else 7 - m.rank) * cell)
            put(Pieces.of(m.role, m.white, dark), at, cell)
            if (m.fallen) put(cross, at + Offset(cell * 0.09f, cell * 0.09f), cell * 0.82f)
        }
    }
}

/** Where a piece stands as it's drawn, on its way to where it is. In squares. */
private class Stand(at: Offset, there: Float) {
    val at = Animatable(at, Offset.VectorConverter)
    val there = Animatable(there)
    val fallen = Animatable(0f)
}

private val glide = CubicBezierEasing(0.3f, 0f, 0.15f, 1f)
private const val GLIDE = 340

/**
 * The one you play on, in its frame. Press a piece and then where it should go, or
 * drag it there: under the finger it's drawn larger and higher, and its square is
 * ringed. Held a moment where nothing can be picked up, the finger draws an arrow.
 */
@Composable
internal fun Board(cell: Dp, edge: Dp, modifier: Modifier = Modifier) {
    val c = ink
    val g = Grain.of(c)
    val still = LocalStill.current
    val haptic = LocalHapticFeedback.current
    val one = with(LocalDensity.current) { cell.toPx() }
    val men = Table.men
    val flipped = Table.flipped
    val holds = Table.holds

    fun spot(m: Man) = Offset((if (flipped) 7 - m.file else m.file).toFloat(), (if (flipped) m.rank else 7 - m.rank).toFloat())
    val stands = remember { ArrayList<Stand>() }
    var kinds by remember { mutableStateOf(emptyList<Boolean>()) }

    /** Under your finger, in squares; the piece is lifted once the finger has moved. */
    var finger by remember { mutableStateOf(Offset.Zero) }
    var lifted by remember { mutableStateOf(false) }
    var drawing by remember { mutableStateOf(false) }

    // another position altogether stands there at once
    val fresh = men.map { it.white }.let { now -> if (now != kinds) now.also { kinds = it } else null } != null
    if (fresh) {
        stands.clear()
        men.forEach { stands += Stand(spot(it), if (it.gone) 0f else 1f) }
    }
    LaunchedEffect(men, flipped, holds, still) {
        val dropped = lifted && holds < 0
        men.forEachIndexed { i, m ->
            val s = stands.getOrNull(i) ?: return@forEachIndexed
            val to = spot(m)
            if (holds != i && s.at.targetValue != to || s.at.value != to && holds != i) launch {
                // let go near its square, it hasn't far to go
                val near = (s.at.value - to).getDistance() < 1.6f && dropped
                if (still) s.at.snapTo(to) else s.at.animateTo(to, tween(if (near) 110 else GLIDE, easing = glide))
            }
            launch { if (!m.gone || still) s.there.snapTo(if (m.gone) 0f else 1f) else s.there.animateTo(0f, tween(GLIDE * 13 / 10)) }
            launch { if (!m.fallen) s.fallen.snapTo(0f) else s.fallen.animateTo(0.92f, tween(if (still) 0 else 320, if (still) 0 else GLIDE)) }
        }
        if (dropped) lifted = false
    }
    LaunchedEffect(holds, lifted) {
        val s = stands.getOrNull(holds) ?: return@LaunchedEffect
        // where it's drawn, so that it goes on from there when it's let go
        if (lifted) androidx.compose.runtime.snapshotFlow { finger }.collect { s.at.snapTo(it - Offset(0.5f, 1.05f)) }
    }

    val arrows = remember(Table.arrows, one) {
        Table.arrows.mapNotNull { a -> runCatching { PathParser().parsePathString(a.path).toPath().apply { transform(Matrix().apply { scale(one, one) }) } }.getOrNull()?.let { it to a.best } }
    }
    val text = rememberTextMeasurer()
    val large = LocalDensity.current.fontScale
    val letters = remember(c.dark, large) {
        // in the corners of the squares: they can't grow with the phone's text
        val s = Type.tiny.copy(fontSize = 9.sp / large, lineHeight = 10.sp / large, fontWeight = FontWeight.W600)
        fun of(t: String, on: Color) = text.measure(t, s.copy(color = on))
        // on a light square in the dark one's colour, and the other way about
        Triple("abcdefgh".map { of("$it", g.words) }, "12345678".map { of("$it", g.words) }, Unit)
    }
    val remark = Table.remark
    val sign = remember { Animatable(0f) }
    LaunchedEffect(remark.sign, remark.ply) {
        if (remark.sign == 0) return@LaunchedEffect sign.snapTo(0f)
        sign.snapTo(0f)
        sign.animateTo(1f, tween(if (still) 0 else 170))
    }
    val buzz by rememberUpdatedState(Set.buzz)

    Box(
        modifier.size(cell * 8 + edge * 2).shadow(10.dp, RoundedCornerShape(6.dp), spotColor = Color.Black.copy(alpha = 0.6f)).background(g.frame, RoundedCornerShape(6.dp)).border(1.dp, g.edge, RoundedCornerShape(6.dp))
            .semantics { contentDescription = "Chessboard. ${Table.spoken}" },
    ) {
        Canvas(Modifier.fillMaxSize()) {
            drawImage(veins, dstSize = IntSize(size.width.toInt(), size.height.toInt()), alpha = g.veins + 0.05f, colorFilter = ColorFilter.tint(g.stain))
            drawRect(Color.White.copy(alpha = if (c.dark) 0.09f else 0.75f), Offset(5.dp.toPx(), 1.dp.toPx()), Size(size.width - 10.dp.toPx(), 1.dp.toPx()))
        }
        Canvas(
            Modifier.padding(edge).size(cell * 8).systemGestureExclusion().pointerInput(one) {
                fun square(p: Offset): Pair<Int, Int>? {
                    val x = (p.x / one).toInt()
                    val y = (p.y / one).toInt()
                    if (p.x < 0 || p.y < 0 || x > 7 || y > 7) return null
                    return if (Table.flipped) 7 - x to y else x to 7 - y
                }
                awaitEachGesture {
                    val down = awaitFirstDown()
                    val from = square(down.position) ?: return@awaitEachGesture
                    down.consume()
                    finger = down.position / one
                    lifted = false
                    drawing = false
                    Table.does("press", from.first, from.second)
                    var last = from as Pair<Int, Int>?
                    var moved = false
                    val until = System.currentTimeMillis() + viewConfiguration.longPressTimeoutMillis
                    while (true) {
                        val e = try {
                            if (moved || drawing) awaitPointerEvent() else withTimeout((until - System.currentTimeMillis()).coerceAtLeast(1)) { awaitPointerEvent() }
                        } catch (t: PointerEventTimeoutCancellationException) {
                            moved = true
                            if (Table.holds < 0) {
                                drawing = true
                                haptic.performHapticFeedback(HapticFeedbackType.LongPress)
                                Table.does("scribble", 0, from.first, from.second)
                            }
                            continue
                        }
                        val p = e.changes.firstOrNull { it.id == down.id } ?: break
                        val at = square(p.position)
                        if (p.changedToUp()) {
                            p.consume()
                            if (drawing) at.let { if (it == null) Table.does("scribble", 3, -1, -1) else Table.does("scribble", 2, it.first, it.second) }
                            else if (at == null) Table.does("let_go", -1, -1)
                            else Table.does("let_go", at.first, at.second)
                            break
                        }
                        if (!p.pressed) {
                            Table.does(if (drawing) "scribble" else "let_go", *if (drawing) arrayOf(3, -1, -1) else arrayOf(-1, -1))
                            break
                        }
                        if (!p.positionChanged()) continue
                        p.consume()
                        if (!moved && (p.position - down.position).getDistance() > viewConfiguration.touchSlop) moved = true
                        if (!moved) continue
                        finger = p.position / one
                        if (drawing) {
                            if (at != last) at.let { if (it == null) Table.does("scribble", 1, -1, -1) else Table.does("scribble", 1, it.first, it.second) }
                        } else if (Table.holds >= 0) {
                            lifted = true
                            if (at != last && buzz) haptic.performHapticFeedback(HapticFeedbackType.SegmentFrequentTick)
                        }
                        last = at
                    }
                    drawing = false
                }
            },
        ) {
            fun corner(file: Int, rank: Int) = Offset((if (flipped) 7 - file else file) * one, (if (flipped) rank else 7 - rank) * one)
            val square = Size(one, one)
            drawRect(g.line, Offset(-1.dp.toPx(), -1.dp.toPx()), Size(one * 8 + 2.dp.toPx(), one * 8 + 2.dp.toPx()), style = Stroke(1.dp.toPx()))
            squares(g, one)
            drawImage(veins, dstSize = IntSize((one * 8).toInt(), (one * 8).toInt()), alpha = g.veins, colorFilter = ColorFilter.tint(g.stain))
            for (m in Table.marks) {
                val at = corner(m.file, m.rank)
                when (m.kind) {
                    1 -> drawRect(if (remark.sign > 0) Verdicts.colours[remark.sign - 1].copy(alpha = if (c.dark) 0.34f else 0.38f) else g.last, at, square)
                    2 -> drawRect(g.mark.copy(alpha = 0.13f), at, square)
                    6 -> drawRect(c.mist.copy(alpha = 0.30f), at, square)
                    7 -> drawRect(g.red, at, square)
                    5 -> drawRect(Brush.radialGradient(0f to c.shu.copy(alpha = 0.62f), 0.42f to c.shu.copy(alpha = 0.30f), 0.74f to c.shu.copy(alpha = 0f), center = at + Offset(one / 2, one / 2), radius = one * 0.707f), at, square)
                }
                if (m.kind == 2 || m.kind == 6) drawRect(g.mark.copy(alpha = 0.30f), at, square, style = Stroke(1.dp.toPx()))
            }
            if (Table.coords) for (i in 0..7) {
                val f = letters.first[if (flipped) 7 - i else i]
                drawText(f, topLeft = Offset((i + 1) * one - f.size.width - 2.5.dp.toPx(), 8 * one - f.size.height - 1.dp.toPx()))
                drawText(letters.second[if (flipped) i else 7 - i], topLeft = Offset(2.5.dp.toPx(), i * one + 1.5.dp.toPx()))
            }
            // where the piece in your hand would go
            val aim = if (lifted && holds >= 0) Offset(finger.x.toInt().toFloat(), finger.y.toInt().toFloat()).takeIf { finger.x >= 0 && finger.y >= 0 && it.x < 8 && it.y < 8 } else null
            if (aim != null) drawCircle(g.mark.copy(alpha = 0.16f), one * 0.98f, (aim + Offset(0.5f, 0.5f)) * one)

            men.forEachIndexed { i, m ->
                val s = stands.getOrNull(i) ?: return@forEachIndexed
                if (lifted && i == holds || s.there.value <= 0f) return@forEachIndexed
                val at = s.at.value * one
                put(Pieces.of(m.role, m.white, c.dark), at + Offset(one * 0.02f, one * 0.01f), one * 0.96f, s.there.value)
                if (s.fallen.value > 0f) put(cross, at + Offset(one * 0.09f, one * 0.09f), one * 0.82f, s.fallen.value)
            }
            for (m in Table.marks) {
                val at = corner(m.file, m.rank) + Offset(one / 2, one / 2)
                if (m.kind == 3) drawCircle(g.mark.copy(alpha = 0.22f), one * 0.135f, at)
                if (m.kind == 4) drawCircle(g.mark.copy(alpha = 0.30f), one * 0.44f, at, style = Stroke(one * 0.055f))
            }
            for ((p, best) in arrows) drawPath(p, if (best) g.best else g.arrow)
            if (remark.sign > 0) {
                val full = one * 0.46f * (0.6f + 0.4f * sign.value)
                val at = corner(remark.file, remark.rank) + Offset(one * 0.90f, one * 0.10f)
                // at the board's edge it stays on it
                put(Verdicts.of(remark.sign), Offset((at.x - full / 2).coerceIn(0f, one * 8 - full), (at.y - full / 2).coerceAtLeast(0f)), full, sign.value)
            }
            men.getOrNull(holds)?.takeIf { lifted }?.let { m ->
                val big = one * 1.75f
                put(Pieces.of(m.role, m.white, c.dark), finger * one - Offset(big / 2, big * 0.98f), big)
            }
        }
        Blind(cell, edge, men)
        if (Table.picking > 0) Promote(cell, edge)
    }
}

/** With a screen reader every square is something of its own. */
@Composable
private fun Blind(cell: Dp, edge: Dp, men: List<Man>) {
    val context = LocalContext.current
    val on = remember { context.getSystemService(AccessibilityManager::class.java)?.isTouchExplorationEnabled == true }
    if (!on) return
    for (i in 0 until 64) {
        val file = if (Table.flipped) 7 - i % 8 else i % 8
        val rank = if (Table.flipped) i / 8 else 7 - i / 8
        val m = men.find { !it.gone && it.file == file && it.rank == rank }
        val what = "${'a' + file}${rank + 1}" + if (m == null) "" else ", ${if (m.white) "white" else "black"} ${names[m.role - 1]}"
        val can = Table.marks.any { it.file == file && it.rank == rank && it.kind in 3..4 }
        Box(Modifier.offset(edge + cell * (i % 8), edge + cell * (i / 8)).size(cell).clickable {
            Table.does("press", file, rank)
            Table.does("let_go", file, rank)
        }.semantics { contentDescription = what + if (can) ", it can go here" else "" })
    }
}

/** A pawn has arrived: what it becomes. Anywhere else on the board: rather not. */
@Composable
private fun Promote(cell: Dp, edge: Dp) {
    val white = Table.picking == 1
    val up = white != Table.flipped
    val wide = maxOf(cell, 52.dp)
    val shape = RoundedCornerShape(Round.l)
    Box(Modifier.fillMaxSize().background(Grain.of(ink).frame.copy(alpha = 0.55f)).pointerInput(Unit) {
        awaitEachGesture {
            awaitFirstDown().consume()
            Table.does("promote", 0)
        }
    }) {
        val file = if (Table.flipped) 7 - Table.pickingFile else Table.pickingFile
        val all = cell * 8 + edge * 2
        val w = wide * 4 + 16.dp
        Row(
            Modifier.offset((edge + cell * file + cell / 2 - w / 2).coerceIn(4.dp, all - w - 4.dp), if (up) cell * 0.5f else all - wide - 16.dp - cell * 0.5f)
                .shadow(16.dp, shape).background(ink.raised, shape).border(1.dp, ink.ruleStrong, shape).padding(8.dp),
        ) {
            for (r in listOf(5, 2, 4, 3)) Box(Modifier.size(wide).press(RoundedCornerShape(Round.m)) { Table.does("promote", r) }.semantics { contentDescription = names[r - 1].replaceFirstChar(Char::uppercase) }) {
                Token(r, white, wide)
            }
        }
    }
}

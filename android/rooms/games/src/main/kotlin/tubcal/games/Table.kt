// The table: the board on the sand, who sits on each side of it, and under it what
// the desktop has on its slip of paper: the moves, what can be done, the look back,
// a puzzle's words. On a wide screen the slip stands beside the board.
package tubcal.games

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.SizeTransform
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.focusable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.horizontalDrag
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.isAltPressed
import androidx.compose.ui.input.key.isCtrlPressed
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.input.key.utf16CodePoint
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInRoot
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import tubcal.R
import tubcal.core.*
import tubcal.core.Entry
import tubcal.ui.*

@Composable
internal fun TablePage(e: Entry) {
    var sheet by remember { mutableStateOf("") }
    // a keyboard joined to the phone plays as at the desk: "e2e4", and the arrows
    val keys = remember { FocusRequester() }
    LaunchedEffect(Unit) { runCatching { keys.requestFocus() } }
    BoxWithConstraints(Modifier.fillMaxSize().focusRequester(keys).onKeyEvent { k ->
        if (k.type != KeyEventType.KeyDown || k.isCtrlPressed || k.isAltPressed) return@onKeyEvent false
        val t = when (k.key) {
            Key.DirectionLeft -> "LeftArrow"
            Key.DirectionRight -> "RightArrow"
            Key.MoveHome -> "Home"
            Key.MoveEnd -> "End"
            Key.Backspace -> "Backspace"
            else -> k.utf16CodePoint.takeIf { it in 33..126 }?.toChar()?.toString() ?: return@onKeyEvent false
        }
        Hands.send { Lib.ask("key", "text" to t) }
        true
    }.focusable()) {
        with(Sand) { Garden(table = true) }
        val (w, h) = maxWidth to maxHeight
        val wide = w > h * 0.95f && w > 560.dp
        // a phone on its side: the board takes all the height there is, and who plays stands beside it
        val low = wide && h < 480.dp
        Column(Modifier.fillMaxSize()) {
            Row(Modifier.statusBarsPadding().fillMaxWidth().height(if (wide) 46.dp else 52.dp).padding(horizontal = 6.dp), Arrangement.spacedBy(2.dp), Alignment.CenterVertically) {
                RoundButton(R.drawable.ic_arrow_left, "Back", tint = ink.ink) { Nav.back() }
                Text(Table.kicker.uppercase(), Modifier.weight(1f).padding(horizontal = 4.dp), ink.ink2, style = Type.kicker, maxLines = 1, overflow = TextOverflow.Ellipsis)
                RoundButton(R.drawable.ic_refresh_cw, "Turn the board round", glyph = 18.dp) { Table.does("turn_round") }
                if (Table.view == "look") RoundButton(R.drawable.ic_ellipsis, "More") { sheet = "more" }
            }
            // there's nothing to show yet, or the page is on its way out
            if (Table.view.isEmpty()) return@Column
            val puzzle = Table.view == "puzzle"
            if (wide) Row(Modifier.weight(1f).fillMaxWidth().windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal + WindowInsetsSides.Bottom)).padding(start = 14.dp, end = 14.dp, bottom = 10.dp), Arrangement.spacedBy(18.dp)) {
                BoxWithConstraints(Modifier.weight(1.25f).fillMaxHeight(), Alignment.Center) {
                    val cell = cellOf(minOf(maxWidth, maxHeight - if (puzzle || low) 0.dp else 88.dp))
                    Seated(cell, puzzle || low)
                }
                Column(Modifier.weight(1f).fillMaxHeight().background(ink.panel.copy(alpha = 0.90f), RoundedCornerShape(Round.l)).border(1.dp, ink.rule, RoundedCornerShape(Round.l)).padding(vertical = if (low) 8.dp else 14.dp)) {
                    if (low && !puzzle) {
                        Plate(Table.top, Modifier.padding(horizontal = 12.dp))
                        Plate(Table.bottom, Modifier.padding(horizontal = 12.dp))
                        Rule(Modifier.padding(horizontal = 16.dp, vertical = 4.dp))
                    }
                    Under({ sheet = it })
                }
            } else {
                // the board leaves room for the rest: on a tablet held upright, and on a small phone,
                // where the rest is said shorter so that the board can be larger
                val large = LocalDensity.current.fontScale.coerceAtLeast(1f)
                val bars = with(LocalDensity.current) { (WindowInsets.statusBars.getTop(this) + WindowInsets.navigationBars.getBottom(this)).toDp() }
                fun left(tight: Boolean) = h - bars - 66.dp - plate(tight, large) * 2 - if (tight) 72.dp + 56.dp * large else 111.dp + 112.dp * large
                val tight = left(false) < w - 36.dp
                // a puzzle has no moves written under it
                val room = if (tight && puzzle) h - bars - 66.dp - plate(true, large) - 124.dp - 54.dp * large else left(tight)
                val cell = cellOf(minOf(w - 16.dp, room).coerceAtLeast(200.dp))
                // where it lies in a game, too
                Box(Modifier.fillMaxWidth().padding(top = if (puzzle) plate(tight, large) else 0.dp), Alignment.TopCenter) { Seated(cell, puzzle, tight) }
                Column(Modifier.weight(1f).fillMaxWidth().padding(top = if (puzzle) 20.dp else 6.dp).navigationBarsPadding().padding(bottom = 8.dp)) { Under({ sheet = it }, tight) }
            }
        }
    }
    when (sheet) {
        "resign" -> Sure(
            if (Table.unanswered) "Take the invitation back?" else "Give up this game?",
            when {
                Table.code.isNotEmpty() -> "The code won't open this board any more."
                Table.unanswered -> "They can't sit down with it any more."
                else -> "It ends here, and your opponent wins."
            },
            if (Table.unanswered) "Take it back" else "Give up", { sheet = "" },
        ) { Table.does("resign") }
        "delete" -> Sure("Delete this game?", "Its moves and what the computer made of them go from this phone.", "Delete", { sheet = "" }) { Table.does("forget") }
        "more" -> Sheet({ sheet = "" }) { close ->
            if (Table.againText.isNotEmpty() && Table.looked) Line(Table.againText, R.drawable.ic_rotate_ccw) { close { Table.does("again") } }
            Line("Copy as PGN", R.drawable.ic_copy, "The moves as other chess programs read them") { close { Table.does("copy_game") } }
            Line("Delete this game", R.drawable.ic_trash_2, danger = true) { close { sheet = "delete" } }
        }
    }
    Asking()
}

private val EDGE = 7.dp

/** Whole pixels to a square, so its edges are sharp. */
@Composable
private fun cellOf(all: Dp): Dp = with(LocalDensity.current) { ((all - EDGE * 2).toPx() / 8).toInt().toDp() }

@Composable
private fun Seated(cell: Dp, alone: Boolean, tight: Boolean = false) {
    val density = LocalDensity.current.density
    Column(horizontalAlignment = Alignment.CenterHorizontally) {
        val w = cell * 8 + EDGE * 2
        if (!alone) Plate(Table.top, Modifier.width(w), tight)
        Board(cell, EDGE, Modifier.onGloballyPositioned {
            val at = it.positionInRoot() / density
            val b = Rect(at.x, at.y, at.x + it.size.width / density, at.y + it.size.height / density)
            if (b == Sand.board) return@onGloballyPositioned
            Sand.board = b
            // Rust sends the wave from where a piece lands, with the desktop's own margins round the squares
            val m = if (Table.coords) 24f else 13f
            val f = b.deflate(EDGE.value)
            Hands.send { Lib.ask("board", "x" to f.left - m, "y" to f.top - m, "w" to f.width + 2 * m, "h" to f.height + 2 * m) }
        })
        if (!alone) Plate(Table.bottom, Modifier.width(w), tight)
    }
}

/** How high a name stands beside the board: with what's said of them under it, or next to it. */
private fun plate(tight: Boolean, large: Float) = (if (tight) 34.dp else 44.dp) * large

/** Who sits there: their name, what they've taken, and the time they have. */
@Composable
private fun Plate(s: Seat, modifier: Modifier, tight: Boolean = false) = Row(modifier.height(plate(tight, LocalDensity.current.fontScale.coerceAtLeast(1f))).padding(horizontal = 4.dp), Arrangement.spacedBy(9.dp), Alignment.CenterVertically) {
    Token(6, s.white, 27.dp)
    Column(Modifier.weight(1f)) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(7.dp)) {
            Text(s.name, Modifier.weight(1f, false), style = Type.strong, maxLines = 1, overflow = TextOverflow.Ellipsis)
            if (s.here > 0) Box(Modifier.size(7.dp).then(if (s.here == 1) Modifier.background(ink.moss, CircleShape) else Modifier.border(1.dp, ink.ink4, CircleShape)).semantics { contentDescription = if (s.here == 1) "They're here" else "They aren't here" })
            if (tight && s.note.isNotEmpty()) Text(s.note, color = ink.ink3, style = Type.tiny, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        if (!tight && s.note.isNotEmpty()) Text(s.note, color = ink.ink3, style = Type.tiny, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
    // what's alike lies half over each other, as taken pieces do
    if (s.taken.isNotEmpty() || s.lead.isNotEmpty()) Row(verticalAlignment = Alignment.CenterVertically) {
        Row(horizontalArrangement = Arrangement.spacedBy((-5).dp)) {
            for ((role, all) in s.taken.groupBy { it }) Row(horizontalArrangement = Arrangement.spacedBy((-13).dp)) { all.forEach { _ -> Token(role, !s.white, 21.dp) } }
        }
        if (s.lead.isNotEmpty()) Text(s.lead, Modifier.padding(start = 5.dp), ink.ink2, style = Type.small)
    }
    if (s.clock.isNotEmpty()) Text(
        s.clock, Modifier.background(if (s.turn) ink.panel else androidx.compose.ui.graphics.Color.Transparent, RoundedCornerShape(Round.s)).border(1.dp, if (s.turn) ink.ruleStrong else ink.rule, RoundedCornerShape(Round.s)).padding(horizontal = 11.dp, vertical = 4.dp),
        if (s.low) ink.shu else if (s.turn) ink.ink else ink.ink3, style = Type.strong.copy(fontFeatureSettings = "tnum"),
    )
}

// ── under the board ─────────────────────────────────────────────────────────

@Composable
private fun ColumnScope.Under(sheet: (String) -> Unit, tight: Boolean = false) {
    val view = Table.view
    Column(Modifier.weight(1f).fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = Gap.edge, vertical = 4.dp), Arrangement.spacedBy(12.dp)) {
        // looked at, the moves are what counts: how it ended takes one line
        if (view == "look" && Table.looked || tight && view != "puzzle" && Table.code.isEmpty()) Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(10.dp)) {
            Text(Table.title, Modifier.alignByBaseline(), style = Type.h3.copy(fontSize = 19.sp, lineHeight = 24.sp))
            Text(Table.line, Modifier.weight(1f).alignByBaseline(), ink.ink3, style = Type.small, maxLines = 1, overflow = TextOverflow.Ellipsis)
        } else Column(Modifier.fillMaxWidth(), Arrangement.spacedBy(2.dp)) {
            AnimatedContent(Table.title, transitionSpec = { fadeIn(Calm.EASY.let { tween(it) }) togetherWith fadeOut(tween(Calm.QUICK)) }, label = "title") {
                Text(it, style = Type.h3.copy(fontSize = 23.sp, lineHeight = 28.sp))
            }
            if (Table.line.isNotEmpty()) Text(Table.line, color = ink.ink2, style = Type.small)
        }
        if (Table.code.isNotEmpty()) Code()
        when (view) {
            "puzzle" -> Riddle()
            "look" -> Course()
        }
    }
    if (view != "puzzle" && Table.code.isEmpty()) Moves(tight)
    // what a friend asks takes the place of what you could do: under the moves it's always in reach
    AnimatedContent(Table.asks to Table.asksYes, transitionSpec = { fadeIn(tween(Calm.EASY)) togetherWith fadeOut(tween(Calm.QUICK)) using SizeTransform(false) }, label = "foot") { (asks, yes) ->
        if (asks.isEmpty()) Foot(view, sheet, tight) else Asked(asks, yes)
    }
}

/** They'd like a draw, or a move back. */
@Composable
private fun Asked(words: String, yes: String) = Column(
    Modifier.fillMaxWidth().padding(horizontal = 14.dp).padding(top = 6.dp).background(ink.raised, RoundedCornerShape(Round.l)).border(1.dp, ink.ruleStrong, RoundedCornerShape(Round.l)).padding(14.dp), Arrangement.spacedBy(12.dp),
) {
    Text(words, Modifier.padding(horizontal = 2.dp).semantics { liveRegion = LiveRegionMode.Polite }, style = Type.strong)
    Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        Button("No, thank you", Modifier.weight(1f), kind = Kind.Line, small = true) { Table.does("answer", false) }
        Button(yes, Modifier.weight(1f), small = true, caps = false) { Table.does("answer", true) }
    }
}

/** The code you give a friend. */
@Composable
private fun Code() = Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
    Box(Modifier.fillMaxWidth().background(ink.sunken, RoundedCornerShape(Round.l)).padding(vertical = 18.dp, horizontal = 8.dp), Alignment.Center) {
        Text(Table.code, style = Type.strong.copy(fontSize = 18.sp, letterSpacing = 0.05.em, fontFamily = Face.mono), maxLines = 1, textAlign = TextAlign.Center)
    }
    Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        Button("Send it", Modifier.weight(1f), R.drawable.ic_share) { Window.share("Would you like a game of chess? In Tubcal, under Minigames, choose “With a code” and give this one: ${Table.code}") }
        Button(if (Table.copied) "Copied" else "Copy", icon = if (Table.copied) R.drawable.ic_check else R.drawable.ic_copy, kind = Kind.Line) { Table.does("copy_code") }
    }
    Text("After you leave Tubcal it waits for your friend for half an hour. Come back to it if they need longer.", color = ink.ink3, style = Type.small)
}

/** A puzzle's words. */
@Composable
private fun Riddle() = Column(verticalArrangement = Arrangement.spacedBy(14.dp)) {
    Pick(listOf("easy" to "Easy", "medium" to "Medium", "hard" to "Hard"), Table.level) { Table.does("pick_level", it) }
    if (Table.hint.isNotEmpty()) Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        Glyph(R.drawable.ic_lightbulb, 17.dp, ink.mist, Modifier.padding(top = 1.dp))
        Text(Table.hint, color = ink.ink2, style = Type.small)
    }
    if (Table.solved.isNotEmpty()) Text(Table.solved, color = ink.ink3, style = Type.small)
}

/** What the computer makes of the game: how it went, move by move, and a word on the one you're at. */
@Composable
private fun Course() = Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
    if (!Table.looked && Table.plies > 1) {
        if (Table.looking < 0) Button("See where it turned", Modifier.fillMaxWidth(), R.drawable.ic_chart_column, Kind.Soft, caps = false) { Table.does("look") }
        else {
            Text("The computer is going through the moves.", color = ink.ink3, style = Type.small)
            Progress(Table.looking, tint = ink.ink3, track = ink.rule, height = 2.dp)
        }
    }
    if (Table.looked && Table.worths.isNotEmpty()) Ridge()
    val r = Table.remark
    if (r.title.isNotEmpty()) Row(Modifier.fillMaxWidth().background(ink.raised.copy(alpha = 0.94f), RoundedCornerShape(Round.l)).border(1.dp, ink.ruleStrong, RoundedCornerShape(Round.l)).padding(start = 13.dp, end = 4.dp, top = 11.dp, bottom = 12.dp), Arrangement.spacedBy(12.dp)) {
        Sign(r.sign, 28.dp)
        Column(Modifier.weight(1f).padding(top = 3.dp), Arrangement.spacedBy(3.dp)) {
            Text(r.title, style = Type.strong)
            if (r.words.isNotEmpty()) Text(r.words, color = ink.ink2, style = Type.small)
            if (r.note.isNotEmpty()) Text(r.note, color = ink.ink3, style = Type.tiny)
        }
        RoundButton(R.drawable.ic_x, "Put this away", size = 34.dp, glyph = 14.dp) { Table.does("hush") }
    }
}

/** A fine line for each move, as if raked: above the middle when White stood better. Slide along it. */
@Composable
private fun Ridge() {
    val c = ink
    val worths = Table.worths
    val signs = Table.signs
    val ply = Table.ply
    val haptic = androidx.compose.ui.platform.LocalHapticFeedback.current
    Canvas(Modifier.fillMaxWidth().height(54.dp).semantics { contentDescription = "How the game went, move by move" }.pointerInput(worths.size) {
        var at = -1
        fun go(x: Float) {
            val n = (x / size.width * worths.size).toInt().coerceIn(0, worths.size - 1)
            if (n == at) return
            at = n
            haptic.performHapticFeedback(androidx.compose.ui.hapticfeedback.HapticFeedbackType.SegmentFrequentTick)
            Table.does("to", n)
        }
        awaitEachGesture {
            val d = awaitFirstDown()
            go(d.position.x)
            horizontalDrag(d.id) {
                it.consume()
                go(it.position.x)
            }
            at = -1
        }
    }) {
        val n = worths.size.toFloat()
        val mid = size.height / 2
        drawRect(c.ruleStrong, Offset(0f, mid), Size(size.width, 1.dp.toPx()))
        val step = size.width / n
        val w = (step - 1.dp.toPx()).coerceIn(1f, 5.dp.toPx())
        if (ply < worths.size) drawRoundRect(c.soft, Offset((ply + 0.5f) * step - w / 2 - 4.dp.toPx(), 0f), Size(w + 8.dp.toPx(), size.height), CornerRadius(4.dp.toPx()))
        worths.forEachIndexed { i, v ->
            val h = (kotlin.math.abs(v - 0.5f) * size.height).coerceAtLeast(1f)
            val sign = signs.getOrElse(i) { 0 }
            val tint = if (sign > 0) Verdicts.colours[sign - 1] else if (i == ply) c.ink else if (i < ply) c.ink3 else c.ink4.copy(alpha = 0.7f)
            drawRoundRect(tint, Offset((i + 0.5f) * step - w / 2, if (v > 0.5f) mid - h else mid), Size(w, h), CornerRadius(w / 2))
        }
    }
}

/** The moves in one line, the one you're on in the middle, and the way along them. */
@Composable
private fun Moves(tight: Boolean) {
    val said = Table.said
    val ply = Table.ply
    val state = rememberLazyListState()
    val still = LocalStill.current
    LaunchedEffect(ply, said.size, Table.looked) {
        if (said.isEmpty()) return@LaunchedEffect
        val i = ((ply - 1) / 2).coerceIn(0, said.size - 1)
        val half = -state.layoutInfo.viewportSize.width / 3
        if (still) state.scrollToItem(i, half) else state.animateScrollToItem(i, half)
    }
    Column(Modifier.fillMaxWidth().padding(top = 6.dp)) {
        Rule()
        if (said.isEmpty()) Text("The moves are written here.", Modifier.fillMaxWidth().padding(vertical = 12.dp), ink.ink4, style = Type.small, textAlign = TextAlign.Center)
        else LazyRow(Modifier.fillMaxWidth().height(42.dp), state, PaddingValues(horizontal = Gap.edge - 6.dp), verticalAlignment = Alignment.CenterVertically) {
            itemsIndexed(said, key = { i, _ -> i }) { _, s ->
                Row(Modifier.padding(end = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text(s.number, Modifier.padding(start = 6.dp, end = 1.dp), ink.ink4, style = Type.tiny)
                    Move(s.white, s.white_ply, s.white_mark, ply)
                    Move(s.black, s.black_ply, s.black_mark, ply)
                }
            }
        }
        // each move can be pressed, so this goes first where there's little room
        if (Table.plies > 0 && !tight) Row(Modifier.fillMaxWidth(), Arrangement.Center, Alignment.CenterVertically) {
            RoundButton(R.drawable.ic_skip_back, "The start", glyph = 17.dp, on = ply > 0) { Table.does("to", 0) }
            RoundButton(R.drawable.ic_chevron_left, "One move back", Modifier.width(64.dp), glyph = 22.dp, on = ply > 0) { Table.does("to", ply - 1) }
            Text(if (ply == Table.plies) if (Table.over) "the end" else "now" else "$ply of ${Table.plies}", Modifier.width(84.dp), ink.ink3, style = Type.small, textAlign = TextAlign.Center)
            RoundButton(R.drawable.ic_chevron_right, "One move on", Modifier.width(64.dp), glyph = 22.dp, on = ply < Table.plies) { Table.does("to", ply + 1) }
            RoundButton(R.drawable.ic_skip_forward, "Where it stands", glyph = 17.dp, on = ply < Table.plies) { Table.does("to", Table.plies) }
        }
    }
}

@Composable
private fun Move(text: String, at: Int, mark: Int, ply: Int) {
    if (text.isEmpty()) return
    val on = at == ply
    val shape = RoundedCornerShape(Round.s)
    Row(
        Modifier.height(34.dp).background(if (on) ink.soft else androidx.compose.ui.graphics.Color.Transparent, shape).press(shape, label = if (mark > 0) Verdicts.names[mark - 1] else null) { Table.does("to", at) }.padding(horizontal = 7.dp),
        Arrangement.spacedBy(5.dp), Alignment.CenterVertically,
    ) {
        Text(text, color = if (on) ink.ink else ink.ink2, style = Type.body.copy(fontSize = 14.5.sp, fontWeight = if (on) FontWeight.W600 else FontWeight.W400), maxLines = 1)
        if (mark > 0) Sign(mark, 16.dp)
    }
}

/** What can be done, at the foot. */
@Composable
private fun Foot(view: String, sheet: (String) -> Unit, tight: Boolean = false) = Row(Modifier.fillMaxWidth().padding(horizontal = 14.dp).padding(top = 4.dp), Arrangement.spacedBy(6.dp), Alignment.CenterVertically) {
    @Composable
    fun RowScope.Act(text: String, icon: Int, on: Boolean = true, does: () -> Unit) = if (tight) Row(
        Modifier.weight(1f).press(RoundedCornerShape(Round.m), on, does = does).padding(vertical = 10.dp).dim(!on, 0.35f), Arrangement.spacedBy(7.dp, Alignment.CenterHorizontally), Alignment.CenterVertically,
    ) {
        Glyph(icon, 17.dp, ink.ink2)
        Text(text, color = ink.ink2, style = Type.tiny, maxLines = 1, overflow = TextOverflow.Ellipsis)
    } else Column(
        Modifier.weight(1f).press(RoundedCornerShape(Round.m), on, does = does).padding(vertical = 8.dp).dim(!on, 0.35f), Arrangement.spacedBy(4.dp), Alignment.CenterHorizontally,
    ) {
        Glyph(icon, 19.dp, ink.ink2)
        Text(text, color = ink.ink2, style = Type.tiny, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
    when (view) {
        "play" -> {
            if (Table.backText.isNotEmpty()) Act(Table.backText, R.drawable.ic_undo_2, !Table.backOff) { Table.does("take_back") }
            if (Table.canDraw) Act("Draw", R.drawable.ic_handshake, !Table.drawOff) { Table.does("draw") }
            if (Table.canResign) Act(Table.resignText, if (Table.unanswered) R.drawable.ic_x else R.drawable.ic_flag) { sheet("resign") }
        }
        "look" -> if (Table.againText.isNotEmpty() && !Table.looked) Button(Table.againText, Modifier.weight(1f), R.drawable.ic_rotate_ccw, Kind.Line) { Table.does("again") }
        "puzzle" -> if (Table.found == 2) Button("The next one", Modifier.weight(1f), R.drawable.ic_arrow_right) { Table.does("next") }
        else {
            Button("A hint", Modifier.weight(1f), R.drawable.ic_lightbulb, Kind.Line) { Table.does("hint") }
            Button("Show me", Modifier.weight(1f), kind = Kind.Quiet) { Table.does("show_me") }
        }
    }
}

// The front of the room, and chess's own page: what goes on, and a new game.
package tubcal.games

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import tubcal.R
import tubcal.core.*
import tubcal.core.Entry
import tubcal.ui.*

private val leaf = RoundedCornerShape(Round.l)

/** A sheet of paper on the sand: a little of it shows through. */
@Composable
private fun Modifier.leaf() = clip(leaf).background(ink.panel.copy(alpha = 0.89f)).border(1.dp, ink.rule, leaf)

@Composable
internal fun Front(e: Entry) {
    RoomPage(e, "Minigames", "", listOf(Tab("")), ground = { with(Sand) { Garden() } }) {
        val going = Lobby.going
        Flow(e, pad = PaddingValues(start = 14.dp, end = 14.dp, top = 6.dp, bottom = 90.dp), gap = 12.dp) {
            item("line") { Text(Lobby.headline, Modifier.padding(start = 6.dp, end = 6.dp, bottom = 8.dp), ink.ink2, style = Type.body) }
            itemsIndexed(Lobby.pastimes, key = { _, p -> p.id }) { _, p -> PastimeLeaf(p) }
            if (going.isNotEmpty()) {
                item("left off") { Part("Where you left off") }
                itemsIndexed(going.take(6), key = { _, g -> g.id }) { _, g -> GameLeaf(g, Modifier.animateItem()) }
            }
        }
    }
    Asking()
}

@Composable
private fun Part(text: String) = Kicker(text, Modifier.padding(start = 6.dp, top = 18.dp, bottom = 2.dp).semantics { heading() }, ink.ink2)

@Composable
private fun PastimeLeaf(p: Pastime) {
    val c = ink
    Box(Modifier.fillMaxWidth().height(372.dp).leaf().press(leaf) { Nav.open(p.route) }) {
        // the moon behind the paper, for the ink to stand against
        if (c.dark) Box(Modifier.matchParentSize().drawBehind {
            val r = size.width * 0.72f
            drawCircle(Brush.radialGradient(0f to Color(0x709D988C), 0.42f to Color(0x488F8B81), 0.74f to Color(0x148F8B81), 1f to Color(0x008F8B81), center = Offset(size.width * 0.60f, size.height * 0.34f), radius = r), r, Offset(size.width * 0.60f, size.height * 0.34f))
        })
        if (p.id == "chess") Image(remember { Art.of("chess.png").asImageBitmap() }, null, Modifier.align(Alignment.TopEnd).fillMaxWidth().height(236.dp), contentScale = ContentScale.Crop, alignment = Alignment.CenterEnd, alpha = if (c.dark) 0.92f else 0.86f)
        Column(Modifier.align(Alignment.BottomStart).fillMaxWidth().padding(20.dp), Arrangement.spacedBy(5.dp)) {
            Text(p.name, style = Type.h1)
            Text(p.words, color = c.ink2, style = Type.body)
            Row(Modifier.padding(top = 8.dp), Arrangement.spacedBy(14.dp), Alignment.CenterVertically) {
                Button("Sit down") { Nav.open(p.route) }
                Text(p.line, Modifier.weight(1f), c.ink3, style = Type.small, maxLines = 2, overflow = TextOverflow.Ellipsis)
            }
        }
    }
}

/** A game that goes on: its board at a glance, and whose move it is. */
@Composable
internal fun GameLeaf(g: GameCard, modifier: Modifier = Modifier) = Row(modifier.fillMaxWidth().leaf().press(leaf) { Games.sit(g.id) }.padding(12.dp), Arrangement.spacedBy(14.dp), Alignment.CenterVertically) {
    MiniBoard(g.men, g.flipped, 104.dp)
    Column(Modifier.weight(1f), Arrangement.spacedBy(4.dp)) {
        Text(g.name, style = Type.lead.copy(fontWeight = FontWeight.W500), maxLines = 1, overflow = TextOverflow.Ellipsis)
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            if (g.yours && !g.asked) Dot()
            Text(g.line, color = if (g.yours) ink.ink else ink.ink2, style = Type.small, maxLines = 2, overflow = TextOverflow.Ellipsis)
        }
        Text(g.`when`, color = ink.ink3, style = Type.tiny, maxLines = 1, overflow = TextOverflow.Ellipsis)
        if (g.asked) Row(Modifier.padding(top = 5.dp), Arrangement.spacedBy(8.dp)) {
            Button("Sit down", small = true, caps = false) { Lobby.does("accept", g.id) }
            Button("Not now", kind = Kind.Line, small = true) { Lobby.does("decline", g.id) }
        }
    }
}

// ── chess ───────────────────────────────────────────────────────────────────

@Composable
internal fun ChessPage(e: Entry) {
    val state = rememberLazyListState()
    Box(Modifier.fillMaxSize()) {
        with(Sand) { Garden() }
        Column(Modifier.fillMaxSize()) {
            TopBar("Chess", scrolled(state, 40.dp, 20.dp), over = false)
            val going = Lobby.going
            val finished = Lobby.finished
            Flow(e, state = state, pad = PaddingValues(start = 14.dp, end = 14.dp, bottom = 90.dp), gap = 12.dp) {
                item("chess") { Text("Chess", Modifier.padding(horizontal = 6.dp).semantics { heading() }, style = Type.h1) }
                if (going.isNotEmpty()) {
                    item("going") { Part("Going on") }
                    itemsIndexed(going, key = { _, g -> g.id }) { _, g -> GameLeaf(g, Modifier.animateItem()) }
                }
                item("new") { Part("A new game") }
                item("friend") { WithFriend() }
                item("computer") { WithComputer() }
                item("puzzles") { Puzzles() }
                if (finished.isNotEmpty()) {
                    item("finished") { Part("Finished") }
                    item("ended") {
                        Column(Modifier.fillMaxWidth().leaf().padding(vertical = 4.dp)) { finished.forEachIndexed { i, g -> Ended(g, i == 0) } }
                    }
                    if (Lobby.more > 0) item("more") { Box(Modifier.fillMaxWidth(), Alignment.Center) { Button("${Lobby.more} more", icon = R.drawable.ic_chevron_down, kind = Kind.Quiet, small = true) { Lobby.does("more_finished") } } }
                }
            }
        }
    }
    Asking()
}

@Composable
private fun Opening(title: String, words: String, content: @Composable ColumnScope.() -> Unit) = Column(Modifier.fillMaxWidth().leaf().padding(20.dp), Arrangement.spacedBy(4.dp)) {
    Text(title, style = Type.h3)
    Text(words, color = ink.ink3, style = Type.small)
    content()
}

@Composable
private fun WithFriend() = Opening("A friend", "Three ways to sit at the same board.") {
    Spacer(Modifier.height(6.dp))
    Way(R.drawable.ic_key_round, "With a code", "Straight to their Tubcal, no account") { Lobby.does("with_friend", "code") }
    Way(R.drawable.ic_message_square, "Through Chat", "Moves travel as encrypted messages") {
        Hands.send { Games.reach() }
        Lobby.does("with_friend", "chat")
    }
    Way(R.drawable.ic_external_link, "On Lichess", "They can play from any browser") { Lobby.does("with_friend", "lichess") }
}

@Composable
private fun Way(icon: Int, title: String, words: String, does: () -> Unit) = Row(Modifier.fillMaxWidth().press(RoundedCornerShape(Round.m), does = does).padding(vertical = 10.dp), Arrangement.spacedBy(16.dp), Alignment.CenterVertically) {
    Glyph(icon, 20.dp, ink.ink2)
    Column(Modifier.weight(1f), Arrangement.spacedBy(1.dp)) {
        Text(title, style = Type.strong)
        Text(words, color = ink.ink3, style = Type.small)
    }
    Glyph(R.drawable.ic_chevron_right, 16.dp, ink.ink4)
}

@Composable
private fun WithComputer() = Opening("The computer", "It plays on this phone, offline, and you can take moves back.") {
    Pebbles(Lobby.level, Modifier.padding(top = 12.dp)) { Lobby.does("pick_computer_level", it) }
    Text(Lobby.levelName, color = ink.ink2, style = Type.small)
    Row(Modifier.fillMaxWidth().padding(top = 12.dp), Arrangement.SpaceBetween, Alignment.CenterVertically) {
        Sides(Lobby.side) { Lobby.does("pick_side", it) }
        Button("Begin") { Lobby.does("begin") }
    }
}

@Composable
private fun Puzzles() = Opening("Puzzles", "A position from somebody's game, and a move or three to find in it.") {
    Row(Modifier.fillMaxWidth().padding(top = 4.dp), Arrangement.spacedBy((-8).dp, Alignment.CenterHorizontally), Alignment.Bottom) {
        Token(2, false, 72.dp)
        Token(5, true, 90.dp)
        Token(1, false, 56.dp)
    }
    Row(Modifier.fillMaxWidth().padding(top = 12.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
        Text(Lobby.puzzles, Modifier.weight(1f), ink.ink3, style = Type.small)
        Button("Begin") { Lobby.does("puzzles") }
    }
}

/** How strong the computer plays: eight pebbles, the smallest first. */
@Composable
private fun Pebbles(on: Int, modifier: Modifier = Modifier, does: (Int) -> Unit) = Row(modifier.fillMaxWidth(), Arrangement.SpaceBetween, Alignment.CenterVertically) {
    val c = ink
    for (n in 1..8) Box(Modifier.size(width = 36.dp, height = 40.dp).press(CircleShape, role = Role.RadioButton) { does(n) }.semantics { contentDescription = "Level $n"; selected = n == on }, Alignment.Center) {
        val size = (11 + n * 2.1f).dp
        Canvas(Modifier.size(size, size * 0.86f)) {
            val lit = n <= on
            drawOval(Brush.verticalGradient(if (lit) listOf(c.ink2, c.ink3) else listOf(c.sunken, c.sunken)), Offset.Zero, this.size)
            if (!lit) drawOval(c.ruleStrong, Offset.Zero, this.size, style = androidx.compose.ui.graphics.drawscope.Stroke(1.dp.toPx()))
            // the light from the upper left
            else drawOval(Color.White.copy(alpha = if (c.dark) 0.28f else 0.20f), Offset(this.size.width * 0.18f, this.size.height * 0.12f), Size(this.size.width * 0.42f, this.size.height * 0.30f))
        }
    }
}

/** Which pieces are yours: white, either, black. */
@Composable
internal fun Sides(on: String, does: (String) -> Unit) = Row(horizontalArrangement = Arrangement.spacedBy(7.dp)) {
    val shape = RoundedCornerShape(Round.m)
    for ((s, name) in listOf("white" to "You have White", "either" to "Either", "black" to "You have Black")) Box(
        Modifier.size(if (s == "either") 62.dp else 46.dp, 46.dp).background(if (on == s) ink.soft else Color.Transparent, shape).border(1.dp, if (on == s) ink.ink3 else ink.rule, shape)
            .press(shape, role = Role.RadioButton) { does(s) }.semantics { contentDescription = name; selected = on == s }, Alignment.Center,
    ) {
        Row(horizontalArrangement = Arrangement.spacedBy((-14).dp)) {
            if (s != "black") Token(6, true, 31.dp)
            if (s != "white") Token(6, false, 31.dp)
        }
    }
}

@Composable
private fun Ended(g: GameCard, first: Boolean) {
    if (!first) Rule(Modifier.padding(horizontal = 18.dp))
    Row(Modifier.fillMaxWidth().press { Games.sit(g.id) }.padding(horizontal = 18.dp, vertical = 12.dp), Arrangement.spacedBy(14.dp), Alignment.CenterVertically) {
        val c = ink.ink2
        // won: a full stone; lost: an empty one; drawn: half
        Canvas(Modifier.size(13.dp)) {
            drawCircle(c, style = androidx.compose.ui.graphics.drawscope.Stroke(1.3.dp.toPx()))
            if (g.ended == 1) drawCircle(c) else if (g.ended == 3) drawArc(c, 90f, 180f, true)
        }
        Column(Modifier.weight(1f), Arrangement.spacedBy(1.dp)) {
            Text(g.name, style = Type.body.copy(fontWeight = FontWeight.W500), maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(g.line, color = ink.ink2, style = Type.small, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        Text(g.`when`, color = ink.ink3, style = Type.tiny)
    }
}

/** On Today: the games that wait for you. */
@Composable
internal fun OnToday() = Column {
    val mine = Lobby.going.filter { it.yours }
    tubcal.pages.RoomHead("games", if (Lobby.waiting == 1) "A game waits for you" else "${Lobby.waiting} games wait for you")
    Column(Modifier.padding(horizontal = 14.dp), Arrangement.spacedBy(10.dp)) { mine.take(2).forEach { GameLeaf(it) } }
}

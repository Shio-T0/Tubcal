// Asking a friend to a game, and the room's part of Settings.
package tubcal.games

import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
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
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import tubcal.R
import tubcal.ui.*

/** What came of something, in a line. */
@Composable
private fun Note(text: String, bad: Boolean = false, modifier: Modifier = Modifier) = Text(text, modifier, if (bad) ink.shu else ink.ink3, style = Type.small)

/** The sheet Rust has opened, if one is. */
@Composable
internal fun Asking() {
    val view = Invite.view
    if (view.isEmpty()) return
    Sheet({ Invite.does("close") }) {
        SheetTitle(
            when (view) {
                "code" -> "A game with a code"
                "chat" -> "A game through Chat"
                else -> "A game on Lichess"
            },
        )
        Column(Modifier.fillMaxWidth().padding(horizontal = Gap.edge).padding(bottom = 10.dp), Arrangement.spacedBy(18.dp)) {
            if (Invite.trouble.isNotEmpty()) {
                Text(Invite.trouble, color = ink.ink2, style = Type.body)
                if (Invite.act.isNotEmpty()) Button(if (Invite.linking) "Waiting for your browser…" else Invite.act, Modifier.fillMaxWidth(), on = !Invite.linking) { Invite.does("fix") }
                if (Invite.note.isNotEmpty()) Note(Invite.note, Invite.bad)
            } else when (view) {
                "code" -> WithCode()
                "chat" -> WithChat()
                else -> WithLichess()
            }
        }
    }
}

/** What's typed is here at once and goes to Rust after; what Rust puts there itself comes back. */
@Composable
private fun Typed(name: String, value: String, hint: String, label: String = "", edited: Boolean = false, done: () -> Unit = {}) {
    var mine by remember { mutableStateOf(value) }
    val sent = remember { HashSet<String>() }
    // its own words come back a moment later, when you may have typed on
    LaunchedEffect(value) { if (!sent.remove(value)) mine = value }
    Field(
        mine,
        {
            mine = it
            sent += it
            Invite.put(name, it)
            if (edited) Invite.does("edited")
        },
        hint = hint, label = label, done = done,
    )
}

@Composable
private fun YourSide() = Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween, Alignment.CenterVertically) {
    Text("Your pieces", color = ink.ink2, style = Type.body)
    Sides(Invite.side) { Invite.put("side", it) }
}

@Composable
private fun WithCode() {
    Text("The two Tubcals talk to each other directly and encrypted. Moves travel while you both have Tubcal open; the game waits when one of you is away.", color = ink.ink2, style = Type.body)
    Typed("name", Invite.name, "Your name", "What your friend sees you as")
    YourSide()
    Button("Make a code", Modifier.fillMaxWidth(), on = !Invite.busy) { Invite.does("make_code") }
    Rule()
    Typed("typed", Invite.typed, "XXXX-XXXX-XXXX-XXXX", "Your friend made one?", edited = true) { Invite.does("use_code") }
    Button(if (Invite.busy) "Looking…" else "Sit down", Modifier.fillMaxWidth(), kind = Kind.Line, busy = Invite.busy, on = !Invite.busy && Invite.typed.isNotEmpty()) { Invite.does("use_code") }
    if (Invite.note.isNotEmpty()) Note(Invite.note, Invite.bad)
    Note("Your friend's device learns your internet address, and yours learns theirs. A public relay (iroh's) helps them find each other and can't read the moves.")
}

@Composable
private fun WithChat() {
    Text("Pick a conversation. The invitation is a message in it, and the moves are encrypted messages that don't show there. You needn't be online together.", color = ink.ink2, style = Type.body)
    if (Invite.friends.isEmpty()) Note("There's no encrypted conversation of two yet. Start one in Chat.", modifier = Modifier.padding(vertical = 14.dp))
    else Column(Modifier.fillMaxWidth().heightIn(max = 300.dp).verticalScroll(rememberScrollState())) {
        for (f in Invite.friends) {
            val on = f.id == Invite.chosen
            val shape = RoundedCornerShape(Round.m)
            Row(Modifier.fillMaxWidth().background(if (on) ink.soft else androidx.compose.ui.graphics.Color.Transparent, shape).press(shape, role = androidx.compose.ui.semantics.Role.RadioButton) { Invite.put("chosen", f.id) }.padding(horizontal = 14.dp, vertical = 10.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text(f.name, style = Type.strong, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    if (f.note.isNotEmpty()) Text(f.note, color = ink.ink3, style = Type.small, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
                if (on) Glyph(R.drawable.ic_check, 18.dp, ink.ink)
            }
        }
    }
    YourSide()
    if (Invite.note.isNotEmpty()) Note(Invite.note, Invite.bad)
    Button(if (Invite.busy) "One moment…" else "Send the invitation", Modifier.fillMaxWidth(), busy = Invite.busy, on = !Invite.busy && Invite.chosen.isNotEmpty()) { Invite.does("send") }
}

@Composable
private fun WithLichess() {
    Text("You play here, as ${Invite.account}. Your friend plays on lichess.org or in its app. The game is casual: it doesn't count for a rating.", color = ink.ink2, style = Type.body)
    Column(verticalArrangement = Arrangement.spacedBy(9.dp)) {
        Typed("typed", Invite.typed, "Name", "Their name on Lichess", edited = true) { Invite.does("send") }
        if (Invite.friends.isNotEmpty()) Row(Modifier.horizontalScroll(rememberScrollState()), Arrangement.spacedBy(7.dp)) {
            for (f in Invite.friends) Chip(f.name, Invite.typed == f.name) {
                Invite.put("typed", f.name)
                Invite.does("edited")
            }
        }
    }
    Column(verticalArrangement = Arrangement.spacedBy(9.dp)) {
        Text("Time to think", color = ink.ink2, style = Type.small)
        FlowRow(horizontalArrangement = Arrangement.spacedBy(7.dp), verticalArrangement = Arrangement.spacedBy(7.dp)) {
            for ((k, n) in listOf("none" to "All you want", "days" to "3 days a move", "30" to "30 minutes", "10" to "10 minutes")) Chip(n, Invite.pace == k) { Invite.put("pace", k) }
        }
    }
    YourSide()
    if (Invite.note.isNotEmpty()) Note(Invite.note, Invite.bad)
    Button(if (Invite.busy) "One moment…" else "Send the challenge", Modifier.fillMaxWidth(), busy = Invite.busy, on = !Invite.busy && Invite.typed.isNotEmpty()) { Invite.does("send") }
}

// ── Settings ────────────────────────────────────────────────────────────────

@Composable
internal fun GamesSettings() {
    var sheet by remember { mutableStateOf("") }
    fun set(name: String, v: Boolean) = GameSet.does("put", name, v)
    Group("The board") {
        Switch("Letters and numbers", "The names of the squares, in the corners of those at the edge.", GameSet.coords) { set("coords", it) }
        Switch("Show where a piece can go", "Small marks, once you've picked it up.", GameSet.dots) { set("dots", it) }
        Switch("The sound of a piece", "A soft tap of wood as it's put down.", GameSet.sounds) { set("sounds", it) }
        Switch("A small buzz", "As a piece you drag goes from square to square.", Set.buzz) { Set.buzz = it }
        Switch("The garden", "Raked sand behind the games. Off: plain paper.", GameSet.garden) { set("garden", it) }
    }
    Group("Friends") {
        Setting("Your name in a game with a code", GameSet.name.ifEmpty { "None yet. Friends see it beside the board." }, R.drawable.ic_pencil, does = { sheet = "name" })
        Switch("Tell me when it's my turn", "A notice when a friend has moved and you're somewhere else.", GameSet.notices) { on -> if (on) Window.notices { set("notices", true) } else set("notices", false) }
        if (GameSet.lichess.isEmpty()) Setting(
            "Link a Lichess account", if (GameSet.linking) "Waiting for your browser…" else "To play friends who use lichess.org. Tubcal asks to play and to send challenges, nothing more. While it's linked and Tubcal is open, it stays connected to lichess.org, so a challenge reaches you.",
            R.drawable.ic_external_link, !GameSet.linking, does = { GameSet.does("link") },
        ) else Setting("Lichess", "Linked as ${GameSet.lichess}", R.drawable.ic_external_link, does = { sheet = "lichess" })
    }
    Group("What's kept") {
        Setting("Finished games", if (GameSet.finished == 0) "None yet. The last 400 are kept." else "${tubcal.core.Fmt.many(GameSet.finished, "game")}. The last 400 are kept.", R.drawable.ic_history, GameSet.finished > 0, does = { sheet = "clear" })
        Setting("Solved puzzles", if (GameSet.solved == 0) "None yet. A solved puzzle doesn't come again." else "${GameSet.solved} solved. They don't come again until you start over.", R.drawable.ic_lightbulb, GameSet.solved > 0, does = { sheet = "puzzles" })
    }
    when (sheet) {
        "name" -> Sheet({ sheet = "" }) { close ->
            var name by remember { mutableStateOf(GameSet.name) }
            SheetTitle("Your name", note = "Friends see it beside the board. In a game through Chat they see your name there.")
            Column(Modifier.padding(horizontal = Gap.edge).padding(bottom = 10.dp), Arrangement.spacedBy(16.dp)) {
                Field(name, { name = it }, hint = "Your name", open = true)
                Button("Save", Modifier.fillMaxWidth()) {
                    GameSet.put("new_name", name)
                    GameSet.does("save_name")
                    close {}
                }
            }
        }
        "lichess" -> Sure("Unlink ${GameSet.lichess}?", "The sign-in is deleted from this phone and from Lichess. Your games stay there.", "Unlink", { sheet = "" }) { GameSet.does("unlink") }
        "clear" -> Sure("Delete the finished games?", "All of them, from this phone. Games on Lichess stay there.", "Delete them", { sheet = "" }) { GameSet.does("clear_finished") }
        "puzzles" -> Sure("Start the puzzles over?", "The ones you've solved can come again.", "Start over", { sheet = "" }, danger = false) { GameSet.does("forget_puzzles") }
    }
}

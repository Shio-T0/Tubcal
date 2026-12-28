package tubcal.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.DialogWindowProvider
import kotlinx.coroutines.launch
import tubcal.R
import tubcal.core.Choice
import tubcal.core.Modules
import tubcal.core.Nav
import tubcal.core.Prefs
import tubcal.core.Say

/** A sheet from the foot of the screen. `close` slides it away first and then does what it's given. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun Sheet(away: () -> Unit, tall: Boolean = false, scroll: Boolean = true, content: @Composable ColumnScope.(close: (() -> Unit) -> Unit) -> Unit) {
    val state = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    val scope = rememberCoroutineScope()
    // one that fills up as it loads has its height from the start
    val least = if (tall) (LocalConfiguration.current.screenHeightDp * 0.62f).dp else 0.dp
    ModalBottomSheet(
        away, Modifier.statusBarsPadding(), sheetState = state, shape = RoundedCornerShape(topStart = Round.sheet, topEnd = Round.sheet), containerColor = ink.surface, contentColor = ink.ink,
        scrimColor = Color(0x8C000000), dragHandle = { Box(Modifier.padding(top = 10.dp, bottom = 14.dp).size(36.dp, 4.dp).background(ink.ruleStrong, CircleShape)) },
        contentWindowInsets = { androidx.compose.foundation.layout.WindowInsets(0, 0, 0, 0) },
    ) {
        // a sheet is a window of its own: Android would put a white strip under its buttons
        val window = (LocalView.current.parent as? DialogWindowProvider)?.window
        SideEffect { window?.isNavigationBarContrastEnforced = false }
        CompositionLocalProvider(LocalContentColor provides ink.ink) {
            Column((if (scroll) Modifier.verticalScroll(rememberScrollState()) else Modifier).fillMaxWidth().heightIn(min = least).navigationBarsPadding().imePadding().padding(bottom = 14.dp)) {
                content { then ->
                    scope.launch { state.hide() }.invokeOnCompletion {
                        away()
                        then()
                    }
                }
            }
        }
    }
}

/** A sheet's own heading. */
@Composable
fun SheetTitle(text: String, kicker: String = "", note: String = "") = Column(Modifier.fillMaxWidth().padding(horizontal = Gap.edge).padding(bottom = 14.dp), Arrangement.spacedBy(3.dp)) {
    if (kicker.isNotEmpty()) Kicker(kicker)
    Title(text, Type.h3, lines = 3)
    if (note.isNotEmpty()) Text(note, color = ink.ink2, style = Type.small)
}

/** One thing to do, in a sheet or a list. */
@Composable
fun Line(
    text: String, icon: Int? = null, note: String = "", modifier: Modifier = Modifier, on: Boolean = true, chosen: Boolean = false, danger: Boolean = false,
    end: (@Composable () -> Unit)? = null, long: (() -> Unit)? = null, does: (() -> Unit)? = null,
) = Row(
    modifier.fillMaxWidth().heightIn(min = 54.dp).then(if (does != null) Modifier.press(on = on, long = long, does = does) else Modifier).padding(horizontal = Gap.edge, vertical = 9.dp).dim(!on),
    Arrangement.spacedBy(16.dp), Alignment.CenterVertically,
) {
    val fg = if (danger) ink.shu else ink.ink
    if (icon != null) Glyph(icon, 20.dp, if (danger) ink.shu else if (chosen) ink.ink else ink.ink2)
    Column(Modifier.weight(1f), Arrangement.spacedBy(1.dp)) {
        Text(text, color = fg, style = if (chosen) Type.strong else Type.body)
        if (note.isNotEmpty()) Text(note, color = ink.ink3, style = Type.small)
    }
    if (end != null) end() else if (chosen) Glyph(R.drawable.ic_check, 18.dp, ink.ink)
}

/** Ask before something that can't be taken back. */
@Composable
fun Sure(title: String, words: String, yes: String, away: () -> Unit, danger: Boolean = true, does: () -> Unit) = Sheet(away) { close ->
    SheetTitle(title, note = words)
    Row(Modifier.fillMaxWidth().padding(horizontal = Gap.edge).padding(top = 6.dp, bottom = 8.dp), Arrangement.spacedBy(10.dp)) {
        Button("Not now", Modifier.weight(1f), kind = Kind.Line, caps = false) { close {} }
        Button(yes, Modifier.weight(1f), kind = if (danger) Kind.Danger else Kind.Paper, caps = false) { close(does) }
    }
}

// ── all the rooms ───────────────────────────────────────────────────────────

@Composable
internal fun RoomsSheet(away: () -> Unit) = Sheet(away) { close ->
    val rooms = Modules.rooms
    if (rooms.isNotEmpty()) {
        Row(Modifier.fillMaxWidth().padding(horizontal = Gap.edge).padding(bottom = 10.dp), verticalAlignment = Alignment.CenterVertically) {
            Text("Rooms", Modifier.weight(1f), style = Type.h3)
            if (rooms.size > 3) Text("Hold one to put it on the bar", color = ink.ink3, style = Type.tiny)
        }
        Column(Modifier.padding(horizontal = 14.dp), Arrangement.spacedBy(8.dp)) {
            rooms.chunked(3).forEach { row ->
                Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(8.dp)) {
                    row.forEach { r -> RoomTile(r, Modifier.weight(1f)) { close { Nav.go(r.id) } } }
                    repeat(3 - row.size) { Spacer(Modifier.weight(1f)) }
                }
            }
        }
    }
    Column(Modifier.padding(top = 14.dp)) {
        Rule(Modifier.padding(horizontal = Gap.edge))
        Spacer(Modifier.size(6.dp))
        Line("Find", R.drawable.ic_search, "In every room, and in Saved") { close { Nav.open("find") } }
        Line("Saved", R.drawable.ic_bookmark) { close { Nav.open("saved") } }
        Line("Settings", R.drawable.ic_settings) { close { Nav.open("settings") } }
    }
}

@Composable
private fun RoomTile(r: Choice, modifier: Modifier, does: () -> Unit) {
    val note = Modules.find(r.id)?.note.orEmpty()
    val here = Nav.room == r.id
    val shape = RoundedCornerShape(Round.l)
    val on = Modules.bar.any { it.id == r.id }
    Column(
        modifier.background(if (here) ink.panel2 else ink.panel, shape).border(1.dp, if (here) ink.ruleStrong else ink.rule, shape)
            .press(shape, long = {
                if (!on) {
                    Prefs.bar = (listOf(r.id) + Modules.bar.map { it.id }).take(3).joinToString(",")
                    Say.it("${r.name} is on the bar")
                }
            }, does = does).padding(14.dp),
        Arrangement.spacedBy(12.dp),
    ) {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            Glyph(r.icon, 22.dp, ink.ink)
            Spacer(Modifier.weight(1f))
            if (note.isNotEmpty()) Pill(note)
        }
        Text(r.name, style = Type.small.copy(fontWeight = FontWeight.W600), maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

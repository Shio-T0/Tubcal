package tubcal.ui

import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusDirection
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.isShiftPressed
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.unit.dp
import kotlin.math.roundToInt
import kotlinx.coroutines.delay
import tubcal.R

/** Where you write. `grows`: one line at first, and up to `lines` as they're filled. */
@Composable
fun Field(
    value: String, change: (String) -> Unit, modifier: Modifier = Modifier, hint: String = "", label: String = "", icon: Int? = null, lines: Int = 1,
    secret: Boolean = false, type: KeyboardType = KeyboardType.Text, action: ImeAction = if (lines > 1) ImeAction.Default else ImeAction.Done,
    round: Boolean = false, grows: Boolean = false, open: Boolean = false, drawn: VisualTransformation = VisualTransformation.None, end: (@Composable () -> Unit)? = null, done: (() -> Unit)? = null,
) {
    var on by remember { mutableStateOf(false) }
    // it takes the keyboard as soon as it's there
    val focus = remember { FocusRequester() }
    // once: coming back to the page doesn't bring the keyboard up again
    var opened by rememberSaveable { mutableStateOf(false) }
    LaunchedEffect(Unit) {
        if (!open || opened) return@LaunchedEffect
        delay(120)
        runCatching { focus.requestFocus() }
        opened = true
    }
    val line by animateColorAsState(if (on) ink.ink3 else ink.rule, Calm.quick(), label = "field")
    val shape = if (round) (if (grows) RoundedCornerShape(24.dp) else CircleShape) else RoundedCornerShape(Round.m + 2.dp)
    val keys = LocalSoftwareKeyboardController.current
    val away = LocalFocusManager.current
    Column(modifier, Arrangement.spacedBy(6.dp)) {
        if (label.isNotEmpty()) Text(label, color = ink.ink2, style = Type.small.copy(fontWeight = FontWeight.W600))
        BasicTextField(
            value, change, Modifier.fillMaxWidth().focusRequester(focus).onFocusChanged { on = it.isFocused }.then(
                // a real keyboard's Enter sends, too; with Shift it's a new line
                if (action != ImeAction.Send || lines == 1) Modifier else Modifier.onPreviewKeyEvent {
                    (it.key == Key.Enter && !it.isShiftPressed).also { mine -> if (mine && it.type == KeyEventType.KeyDown) done?.invoke() }
                },
            ),
            textStyle = Type.body.copy(color = ink.ink), singleLine = lines == 1, minLines = if (grows) 1 else lines, maxLines = if (lines == 1) 1 else if (grows) lines else lines * 3,
            cursorBrush = SolidColor(ink.shu), visualTransformation = if (secret) PasswordVisualTransformation() else drawn,
            keyboardOptions = KeyboardOptions(keyboardType = if (secret) KeyboardType.Password else type, imeAction = action, autoCorrectEnabled = type == KeyboardType.Text && !secret),
            keyboardActions = KeyboardActions(onAny = {
                done?.invoke()
                if (action == ImeAction.Next && away.moveFocus(FocusDirection.Next)) return@KeyboardActions
                keys?.hide()
                away.clearFocus()
            }),
        ) { inner ->
            Row(
                Modifier.background(ink.sunken, shape).border(1.dp, line, shape).heightIn(min = 48.dp).padding(start = if (icon != null || round) 16.dp else 14.dp, end = if (end != null) 4.dp else 14.dp),
                Arrangement.spacedBy(11.dp), if (lines > 1) Alignment.Top else Alignment.CenterVertically,
            ) {
                if (icon != null) Glyph(icon, 18.dp, ink.ink3, Modifier.padding(top = if (lines > 1) 15.dp else 0.dp))
                Box(Modifier.weight(1f).padding(vertical = if (lines > 1) 13.dp else 0.dp), Alignment.CenterStart) {
                    if (value.isEmpty()) Text(hint, color = ink.ink3, style = Type.body, maxLines = if (lines > 1 && !grows) 3 else 1)
                    inner()
                }
                end?.invoke()
            }
        }
    }
}

/** What you're looking for. Asks as you stop typing, and at once on the keyboard's own key. */
@Composable
fun Search(value: String, change: (String) -> Unit, hint: String, modifier: Modifier = Modifier, open: Boolean = false, done: () -> Unit = {}) {
    Field(value, change, modifier, hint, icon = R.drawable.ic_search, action = ImeAction.Search, round = true, open = open, done = done, end = if (value.isEmpty()) null else ({
        RoundButton(R.drawable.ic_x, "Clear", size = 40.dp, glyph = 17.dp) { change("") }
    }))
}

// ── settings ────────────────────────────────────────────────────────────────

/** Some settings that belong together. */
@Composable
fun Group(title: String = "", modifier: Modifier = Modifier, content: @Composable ColumnScope.() -> Unit) = Column(modifier.fillMaxWidth().padding(horizontal = 14.dp).padding(top = if (title.isEmpty()) 10.dp else 22.dp)) {
    if (title.isNotEmpty()) Kicker(title, Modifier.padding(start = 8.dp, bottom = 9.dp))
    val shape = RoundedCornerShape(Round.l)
    Column(Modifier.fillMaxWidth().background(ink.panel, shape).border(1.dp, ink.rule, shape).padding(vertical = 4.dp), content = content)
}

/** A setting's name with what's so now under it. What it does is behind an icon ([about]), as on the desktop. */
@Composable
private fun Named(title: String, words: String, about: String, modifier: Modifier) = Column(modifier, Arrangement.spacedBy(2.dp)) {
    Row(verticalAlignment = Alignment.CenterVertically) {
        Text(title, Modifier.weight(1f, fill = false), style = Type.body)
        if (about.isNotEmpty()) About(title, about)
    }
    if (words.isNotEmpty()) Text(words, color = ink.ink3, style = Type.small)
}

/** Takes 28 dp beside the words and 44 under a finger. */
@Composable
private fun About(title: String, about: String) {
    var open by remember { mutableStateOf(false) }
    RoundButton(
        R.drawable.ic_info, "About “$title”", Modifier.layout { m, c ->
            val p = m.measure(c)
            val w = 28.dp.roundToPx()
            val h = 22.dp.roundToPx()
            layout(w, h) { p.place((w - p.width) / 2, (h - p.height) / 2) }
        }, glyph = 15.dp, tint = ink.ink3,
    ) { open = true }
    if (open) Sheet({ open = false }) { SheetTitle(title, note = about) }
}

@Composable
fun Setting(title: String, words: String = "", icon: Int? = null, on: Boolean = true, about: String = "", does: (() -> Unit)? = null, end: @Composable () -> Unit = {}) = Row(
    Modifier.fillMaxWidth().heightIn(min = 58.dp).then(if (does != null) Modifier.press(on = on, does = does) else Modifier).padding(horizontal = 18.dp, vertical = 10.dp).dim(!on),
    Arrangement.spacedBy(16.dp), Alignment.CenterVertically,
) {
    if (icon != null) Glyph(icon, 20.dp, ink.ink2)
    Named(title, words, about, Modifier.weight(1f))
    end()
}

@Composable
fun Switch(title: String, words: String = "", value: Boolean, active: Boolean = true, about: String = "", change: (Boolean) -> Unit) = Row(
    Modifier.fillMaxWidth().heightIn(min = 58.dp).press(on = active, role = Role.Switch) { change(!value) }
        .semantics { stateDescription = if (value) "On" else "Off" }.padding(horizontal = 18.dp, vertical = 10.dp).dim(!active),
    Arrangement.spacedBy(16.dp), Alignment.CenterVertically,
) {
    Named(title, words, about, Modifier.weight(1f))
    val fill by animateColorAsState(if (value) ink.paper else ink.sunken, Calm.quick(), label = "switch")
    val x by animateDpAsState(if (value) 21.dp else 3.dp, Calm.quick(), label = "switch")
    Box(Modifier.size(44.dp, 26.dp).background(fill, CircleShape).border(1.dp, if (value) ink.paper else ink.ruleStrong, CircleShape)) {
        Box(Modifier.offset(x, 3.dp).size(20.dp).background(if (value) ink.paperInk else ink.ink3, CircleShape))
    }
}

/** One of a few, beside each other. */
@Composable
fun <T> Pick(options: List<Pair<T, String>>, on: T, modifier: Modifier = Modifier, does: (T) -> Unit) = BoxWithConstraints(modifier.fillMaxWidth()) {
    val style = Type.small.copy(fontWeight = FontWeight.W600)
    val measure = rememberTextMeasurer()
    val density = LocalDensity.current
    // as wide as each other, unless one's words don't fit then: large text on a small phone
    val wide = remember(options, density) { options.map { with(density) { measure.measure(it.second, style, maxLines = 1).size.width.toDp() } + 14.dp } }
    val even = (maxWidth - 6.dp - 2.dp * (options.size - 1)) / options.size.coerceAtLeast(1)
    val same = wide.all { it <= even }
    Row(Modifier.fillMaxWidth().heightIn(min = 42.dp).background(ink.sunken, CircleShape).padding(3.dp), Arrangement.spacedBy(2.dp)) {
        options.forEachIndexed { i, (v, name) ->
            val chosen = v == on
            val fill by animateColorAsState(if (chosen) ink.panel2 else ink.sunken, Calm.quick(), label = "pick")
            Box(
                Modifier.weight(if (same) 1f else wide[i].value).height(36.dp).background(fill, CircleShape).then(if (chosen) Modifier.border(1.dp, ink.ruleStrong, CircleShape) else Modifier).press(CircleShape, role = Role.RadioButton) { does(v) },
                Alignment.Center,
            ) { Text(name, color = if (chosen) ink.ink else ink.ink3, style = style, maxLines = 1, softWrap = false) }
        }
    }
}

/** A choice from a longer list: it opens in a sheet. */
@Composable
fun <T> Choose(title: String, words: String = "", options: List<Pair<T, String>>, on: T, about: String = words, does: (T) -> Unit) {
    var open by remember { mutableStateOf(false) }
    Setting(title, words, does = { open = true }) {
        Text(options.find { it.first == on }?.second ?: "", color = ink.ink2, style = Type.small.copy(fontWeight = FontWeight.W600))
        Glyph(R.drawable.ic_chevron_down, 16.dp, ink.ink3)
    }
    if (open) Sheet({ open = false }) { close ->
        SheetTitle(title, note = about)
        options.forEach { (v, name) -> Line(name, chosen = v == on) { close { does(v) } } }
    }
}

/** A value along a line. It's written when you let go, and only a press on the line itself moves it. */
@Composable
fun Slide(title: String, value: Float, range: ClosedFloatingPointRange<Float>, step: Float, show: (Float) -> String, change: (Float) -> Unit) {
    var now by remember(value) { mutableStateOf(value) }
    val tell by rememberUpdatedState(change)
    fun at(x: Float, w: Int): Float = (((range.start + (x / w).coerceIn(0f, 1f) * (range.endInclusive - range.start)) / step).roundToInt() * step).coerceIn(range)
    Column(Modifier.fillMaxWidth().padding(horizontal = 18.dp, vertical = 10.dp), Arrangement.spacedBy(6.dp)) {
        Row {
            Text(title, Modifier.weight(1f), style = Type.body)
            Text(show(now), color = ink.ink2, style = Type.small.copy(fontWeight = FontWeight.W600))
        }
        val c = ink
        Canvas(
            Modifier.fillMaxWidth().height(34.dp).semantics { contentDescription = title; stateDescription = show(now) }
                .pointerInput(range, step) { detectTapGestures { now = at(it.x, size.width); tell(now) } }
                .pointerInput(range, step) { detectHorizontalDragGestures(onDragEnd = { tell(now) }) { p, _ -> p.consume(); now = at(p.position.x, size.width) } },
        ) {
            val h = 4.dp.toPx()
            val y = size.height / 2
            val r = 10.dp.toPx()
            val x = r + (size.width - 2 * r) * ((now - range.start) / (range.endInclusive - range.start))
            drawRoundRect(c.ruleStrong, Offset(0f, y - h / 2), Size(size.width, h), CornerRadius(h))
            drawRoundRect(c.ink2, Offset(0f, y - h / 2), Size(x, h), CornerRadius(h))
            drawCircle(c.paper, r, Offset(x, y))
        }
    }
}

package tubcal.ui

import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.zIndex
import kotlin.math.roundToInt
import tubcal.R

/** Lines of one height in an order of yours: hold a line's grip and move it. Told once, when you let go. */
@Composable
fun <T> Reorder(items: List<T>, key: (T) -> Any, high: Dp, done: (List<T>) -> Unit, modifier: Modifier = Modifier, line: @Composable (T) -> Unit) {
    var order by remember { mutableStateOf(items) }
    var held by remember { mutableStateOf<Any?>(null) }
    var off by remember { mutableFloatStateOf(0f) }
    LaunchedEffect(items) { if (held == null) order = items }
    val tell by rememberUpdatedState(done)
    val h = with(LocalDensity.current) { high.toPx() }
    val feel = LocalHapticFeedback.current
    fun move(k: Any, by: Int): Boolean {
        val i = order.indexOfFirst { key(it) == k }
        val to = (i + by).coerceIn(order.indices)
        if (i < 0 || to == i) return false
        order = order.toMutableList().apply { add(to, removeAt(i)) }
        return true
    }
    Column(modifier.fillMaxWidth()) {
        order.forEach { x ->
            val k = key(x)
            key(k) {
                val mine = held == k
                Row(
                    Modifier.fillMaxWidth().height(high).zIndex(if (mine) 1f else 0f).graphicsLayer {
                        if (mine) {
                            translationY = off
                            scaleX = 1.015f
                            scaleY = 1.015f
                            alpha = 0.92f
                        }
                    }.semantics {
                        customActions = listOf(
                            CustomAccessibilityAction("Move up") { move(k, -1).also { if (it) tell(order) } },
                            CustomAccessibilityAction("Move down") { move(k, 1).also { if (it) tell(order) } },
                        )
                    },
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Box(Modifier.weight(1f)) { line(x) }
                    Box(
                        Modifier.size(48.dp, high).pointerInput(k) {
                            detectDragGestures(
                                onDragStart = {
                                    held = k
                                    off = 0f
                                    feel.performHapticFeedback(HapticFeedbackType.GestureThresholdActivate)
                                },
                                onDragEnd = {
                                    held = null
                                    tell(order)
                                },
                                onDragCancel = {
                                    held = null
                                    order = items
                                },
                            ) { p, d ->
                                p.consume()
                                off += d.y
                                val by = (off / h).roundToInt()
                                if (by != 0 && move(k, by)) {
                                    off -= by * h
                                    feel.performHapticFeedback(HapticFeedbackType.SegmentTick)
                                }
                            }
                        },
                        Alignment.Center,
                    ) { Glyph(R.drawable.ic_grip_vertical, 18.dp, ink.ink4) }
                }
            }
        }
    }
}

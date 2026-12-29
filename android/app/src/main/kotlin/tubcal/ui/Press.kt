package tubcal.ui

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.tween
import androidx.compose.foundation.IndicationNodeFactory
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.interaction.FocusInteraction
import androidx.compose.foundation.interaction.InteractionSource
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.PressInteraction
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.composed
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.graphics.drawscope.ContentDrawScope
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.node.DelegatableNode
import androidx.compose.ui.node.DrawModifierNode
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.Role
import kotlinx.coroutines.launch

/** What a press looks like: the whole of it darkens a little, and lets go slowly. No ripple. */
class PressInk(private val tint: Color) : IndicationNodeFactory {
    override fun create(interactionSource: InteractionSource): DelegatableNode = Node(interactionSource, tint)
    override fun equals(other: Any?) = other is PressInk && other.tint == tint
    override fun hashCode() = tint.hashCode()

    private class Node(private val source: InteractionSource, private val tint: Color) : Modifier.Node(), DrawModifierNode {
        private val on = Animatable(0f)
        override fun onAttach() {
            coroutineScope.launch {
                source.interactions.collect {
                    when (it) {
                        is PressInteraction.Press -> launch { on.animateTo(1f, tween(90)) }
                        is PressInteraction.Release, is PressInteraction.Cancel -> launch { on.animateTo(0f, tween(320)) }
                        is FocusInteraction.Focus -> launch { on.animateTo(0.8f, tween(120)) }
                        is FocusInteraction.Unfocus -> launch { on.animateTo(0f, tween(200)) }
                    }
                }
            }
        }

        override fun ContentDrawScope.draw() {
            drawContent()
            if (on.value > 0f) drawRect(tint.copy(alpha = tint.alpha * on.value))
        }
    }
}

/** Something to press, within a shape. A long press opens what else can be done. */
fun Modifier.press(shape: Shape = RectangleShape, on: Boolean = true, label: String? = null, role: Role? = Role.Button, long: (() -> Unit)? = null, does: () -> Unit) = composed {
    val haptic = LocalHapticFeedback.current
    val clipped = if (shape === RectangleShape) this else clip(shape)
    if (long == null) clipped.clickable(enabled = on, onClickLabel = label, role = role, onClick = does)
    else clipped.combinedClickable(enabled = on, onClickLabel = label, role = role, onLongClick = {
        haptic.performHapticFeedback(HapticFeedbackType.LongPress)
        long()
    }, onClick = does)
}

/** A press without a mark, for pictures and the like. */
@Composable
fun Modifier.touch(on: Boolean = true, does: () -> Unit) = clickable(remember { MutableInteractionSource() }, null, on, onClick = does)

fun Modifier.dim(on: Boolean, to: Float = 0.45f) = if (on) graphicsLayer { alpha = to } else this

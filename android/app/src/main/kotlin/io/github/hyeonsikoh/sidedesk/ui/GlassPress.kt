package io.github.hyeonsikoh.sidedesk.ui

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.tween
import androidx.compose.foundation.IndicationNodeFactory
import androidx.compose.foundation.interaction.InteractionSource
import androidx.compose.foundation.interaction.PressInteraction
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.isSpecified
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.ContentDrawScope
import androidx.compose.ui.node.DelegatableNode
import androidx.compose.ui.node.DrawModifierNode
import androidx.compose.ui.node.invalidateDraw
import kotlinx.coroutines.launch

/** 누를 때 회색 물결 대신 누른 자리에서 번지는 흰 빛. 유리 판에 빛이 맺히는 모양이다. */
object GlassPress : IndicationNodeFactory {
    override fun create(interactionSource: InteractionSource): DelegatableNode = Node(interactionSource)

    override fun equals(other: Any?): Boolean = other === this

    override fun hashCode(): Int = javaClass.hashCode()

    private class Node(private val source: InteractionSource) : Modifier.Node(), DrawModifierNode {
        private val glow = Animatable(0f)
        private var at = Offset.Unspecified

        override fun onAttach() {
            coroutineScope.launch {
                // 목록에서 다시 쓰이는 노드에 지난 빛이 남지 않게 한다.
                glow.snapTo(0f)
                source.interactions.collect { interaction ->
                    when (interaction) {
                        is PressInteraction.Press -> {
                            at = interaction.pressPosition
                            launch { glow.animateTo(1f, tween(120)) { invalidateDraw() } }
                        }
                        is PressInteraction.Release, is PressInteraction.Cancel ->
                            launch { glow.animateTo(0f, tween(320)) { invalidateDraw() } }
                    }
                }
            }
        }

        override fun ContentDrawScope.draw() {
            drawContent()
            val p = glow.value
            if (p <= 0f || size.isEmpty()) return
            val center = if (at.isSpecified) at else this.center
            val radius = maxOf(size.width, size.height) * (0.6f + 0.4f * p)
            drawRect(Color.White.copy(alpha = 0.06f * p))
            drawRect(Brush.radialGradient(listOf(Color.White.copy(alpha = 0.22f * p), Color.Transparent), center, radius))
        }
    }
}

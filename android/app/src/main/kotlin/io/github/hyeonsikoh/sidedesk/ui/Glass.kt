package io.github.hyeonsikoh.sidedesk.ui

import androidx.compose.foundation.background
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.drawOutline
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInRoot
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.toSize

/** 유리 판 뒤에 비치는 바탕의 자리와 크기(루트 기준 px). 판마다 같은 바탕을 자기 자리만큼 다시 그린다. */
class GroundSpot {
    var origin by mutableStateOf(Offset.Zero)
    var size by mutableStateOf(Size.Zero)
}

val LocalGround = staticCompositionLocalOf { GroundSpot() }

/** 바탕의 색 덩어리. 자리는 바탕 크기에 대한 비율, 반지름은 긴 변에 대한 비율 */
private class Blob(val x: Float, val y: Float, val r: Float, val color: Color)

private val DarkBlobs = listOf(
    Blob(0.1f, 0.08f, 0.75f, Color(0xFF2F64A8).copy(alpha = 0.55f)),
    Blob(0.95f, 0.4f, 0.6f, Color(0xFF2A8C86).copy(alpha = 0.4f)),
    Blob(0.35f, 1f, 0.7f, Color(0xFFB8733A).copy(alpha = 0.32f)),
)

private val LightBlobs = listOf(
    Blob(0.1f, 0.08f, 0.75f, Color(0xFF8DB6E6).copy(alpha = 0.75f)),
    Blob(0.95f, 0.4f, 0.6f, Color(0xFF9ED8CF).copy(alpha = 0.65f)),
    Blob(0.35f, 1f, 0.7f, Color(0xFFF2C08C).copy(alpha = 0.6f)),
)

/** 바탕 한 장을 area 크기로 그린다. 판도 이것을 자기 자리로 옮겨 다시 그린다. */
fun DrawScope.drawGround(colors: Colors, area: Size) {
    drawRect(colors.ground, size = area)
    if (!colors.glass) return
    val unit = maxOf(area.width, area.height)
    // 바탕 자리를 아직 모르면(첫 그리기) 색 덩어리는 건너뛴다. 반지름 0 은 그라데이션이 받지 않는다.
    if (unit <= 0f) return
    (if (colors.dark) DarkBlobs else LightBlobs).forEach { blob ->
        val center = Offset(blob.x * area.width, blob.y * area.height)
        val radius = blob.r * unit
        drawCircle(Brush.radialGradient(listOf(blob.color, blob.color.copy(alpha = 0f)), center, radius), radius, center)
    }
}

/** 앱 바탕. 유리 판이 이 바탕의 자리를 읽는다. */
@Composable
fun Modifier.glassGround(): Modifier {
    val colors = Palette
    val spot = LocalGround.current
    return onGloballyPositioned {
        spot.origin = it.positionInRoot()
        spot.size = it.size.toSize()
    }.drawBehind { drawGround(colors, size) }
}

/** 판 안쪽 테두리 두께 */
private val RIM = 1.2.dp

/** 바탕을 조금 키워 비치는 정도. 가장자리에서 바탕이 어긋나 굴절처럼 보인다. */
private const val LENS = 1.08f

/**
 * 유리 판. 뒤의 바탕을 자기 자리만큼 조금 키워 다시 그리고, 흰 막, 위쪽 빛, 빛나는 테두리를 얹는다.
 * tint 는 일이 있는 칸처럼 판에 물들일 색이다. 쉬는 화면처럼 유리가 꺼진 색 한 벌이면 판 색만 칠한다.
 */
@Composable
fun Modifier.glass(shape: Shape, tint: Color = Color.Transparent): Modifier {
    val colors = Palette
    if (!colors.glass) return clip(shape).background(colors.panel)
    val spot = LocalGround.current
    var at by remember { mutableStateOf(Offset.Zero) }
    return onGloballyPositioned { at = it.positionInRoot() }
        .clip(shape)
        .drawWithCache {
            // 붓과 테두리 모양은 크기가 바뀔 때만 다시 만든다.
            val sheen = Brush.verticalGradient(0f to Color.White.copy(alpha = if (colors.dark) 0.1f else 0.3f), 0.45f to Color.Transparent)
            val rim = Brush.verticalGradient(
                listOf(
                    Color.White.copy(alpha = if (colors.dark) 0.38f else 0.95f),
                    Color.White.copy(alpha = 0.04f),
                    Color.White.copy(alpha = if (colors.dark) 0.14f else 0.45f),
                ),
            )
            val outline = shape.createOutline(size, layoutDirection, this)
            val film = if (colors.dark) Color.White.copy(alpha = 0.06f) else Color.White.copy(alpha = 0.4f)
            val stroke = Stroke(RIM.toPx() * 2)
            onDrawBehind {
                val offset = at - spot.origin
                scale(LENS, LENS, pivot = center) {
                    translate(-offset.x, -offset.y) { drawGround(colors, spot.size) }
                }
                drawRect(film)
                if (tint.alpha > 0f) drawRect(tint)
                drawRect(sheen)
                drawOutline(outline, rim, style = stroke)
            }
        }
}

/** 아래로 더 있을 때 끝을 투명하게 지운다. 유리 판 위라 판 색으로 덮을 수 없다. */
fun Modifier.fadeBottom(on: Boolean, height: Dp = 36.dp): Modifier = if (!on) {
    this
} else {
    graphicsLayer(compositingStrategy = CompositingStrategy.Offscreen).drawWithContent {
        drawContent()
        val h = height.toPx()
        drawRect(
            Brush.verticalGradient(listOf(Color.Black, Color.Transparent), startY = size.height - h, endY = size.height),
            topLeft = Offset(0f, size.height - h),
            size = Size(size.width, h),
            blendMode = BlendMode.DstIn,
        )
    }
}

package io.github.hyeonsikoh.sidedesk.ui

import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color

enum class Theme { Light, Dark }

/** 앱 색 한 벌. docs/images 의 screens, hero 그림에서 뽑았다. */
data class Colors(
    val ground: Color,
    val panel: Color,
    val card: Color,
    val raised: Color,
    val side: Color,
    val liquid: Color,
    val accent: Color,
    val ink: Color,
    val muted: Color,
    val danger: Color,
    /** 일이 있는 작은 칸과 작업 중 카드 바탕(hero 의 AI 칸) */
    val hot: Color,
    /** 답변 대기처럼 사람 손이 필요한 것 */
    val waiting: Color,
    /** 시계 숫자 위아래 그라데이션 */
    val digitTop: Color,
    val digitBottom: Color,
    val dark: Boolean,
    /** 판을 유리로 그릴지. 쉬는 화면은 끈다. */
    val glass: Boolean = true,
)

val DarkColors = Colors(
    ground = Color(0xFF101317),
    panel = Color(0xFF22272E),
    // 유리 판 안의 칸은 비치도록 반투명 흰색
    card = Color(0x17FFFFFF),
    raised = Color(0xFF353C45),
    side = Color(0x0FFFFFFF),
    liquid = Color(0x598FAECB),
    accent = Color(0xFF8FAECB),
    ink = Color(0xFFDCE1E7),
    muted = Color(0xFF8B939E),
    danger = Color(0xFFE5484D),
    hot = Color(0x388FAECB),
    waiting = Color(0xFFE0A458),
    digitTop = Color(0xFFD3DEE9),
    digitBottom = Color(0xFF7D93AB),
    dark = true,
)

val LightColors = Colors(
    ground = Color(0xFFE4E9EF),
    panel = Color(0xFFF6F7F9),
    card = Color(0x8CFFFFFF),
    raised = Color(0xFFFFFFFF),
    side = Color(0x66FFFFFF),
    liquid = Color(0x4D4F7090),
    accent = Color(0xFF4F7090),
    ink = Color(0xFF2C333C),
    muted = Color(0xFF6E7783),
    danger = Color(0xFFD93D42),
    hot = Color(0x2E4F7090),
    waiting = Color(0xFFB7791F),
    digitTop = Color(0xFF7F97B0),
    digitBottom = Color(0xFFAABCCE),
    dark = false,
)

/** 쉬는 화면 색. 검은 바탕에 어두운 회색 한 색이라 판과 칸은 보이지 않고 내용만 어둡게 남는다. */
val RestColors = DarkColors.copy(
    ground = Color.Black,
    panel = Color.Black,
    card = Color.Black,
    raised = Color.Black,
    side = Color.Black,
    liquid = Color.Black,
    accent = Color(0xFF3A3F46),
    ink = Color(0xFF3A3F46),
    muted = Color(0xFF3A3F46),
    hot = Color.Black,
    waiting = Color(0xFF3A3F46),
    digitTop = Color(0xFF3A3F46),
    digitBottom = Color(0xFF3A3F46),
    glass = false,
)

val LocalPalette = staticCompositionLocalOf { DarkColors }

/** 지금 테마의 색 */
val Palette: Colors
    @Composable @ReadOnlyComposable get() = LocalPalette.current

@Composable
fun SideDeskTheme(theme: Theme, content: @Composable () -> Unit) {
    CompositionLocalProvider(LocalPalette provides if (theme == Theme.Light) LightColors else DarkColors, content = content)
}

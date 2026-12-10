package io.github.hyeonsikoh.sidedesk.ai

import androidx.compose.ui.unit.em
import io.github.hyeonsikoh.sidedesk.ui.MiniLabel
import io.github.hyeonsikoh.sidedesk.ui.MiniNum
import io.github.hyeonsikoh.sidedesk.ui.MiniSize
import io.github.hyeonsikoh.sidedesk.ui.MiniTile
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.layout.widthIn
import androidx.compose.runtime.getValue
import androidx.compose.runtime.setValue
import androidx.compose.foundation.layout.width
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Outline
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.LayoutDirection
import io.github.hyeonsikoh.sidedesk.link.AiAlert
import androidx.compose.animation.core.Animatable
import io.github.hyeonsikoh.sidedesk.ui.Track
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.scale
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import io.github.hyeonsikoh.sidedesk.link.AiQuestion
import io.github.hyeonsikoh.sidedesk.link.AiSession
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.platform.testTag
import io.github.hyeonsikoh.sidedesk.link.AiState
import io.github.hyeonsikoh.sidedesk.link.AiTool
import io.github.hyeonsikoh.sidedesk.link.AlertKind
import io.github.hyeonsikoh.sidedesk.link.ForgeState
import io.github.hyeonsikoh.sidedesk.ui.Palette
import io.github.hyeonsikoh.sidedesk.ui.fit
import kotlin.math.ceil
import kotlin.math.min

private const val DIM = 0.4f
private val GAP = 8.dp

/** 세션 카드가 이보다 작아지면 줄이지 않고 목록을 민다. */
private const val MIN_UNIT = 56f

fun stateText(state: AiState) = when (state) {
    AiState.Working -> "작업 중"
    AiState.Waiting -> "답변 대기"
    AiState.Done -> "끝남"
    AiState.Unknown -> "알 수 없음"
}

fun alertText(kind: AlertKind) = if (kind == AlertKind.Waiting) "답변 대기" else "작업 끝남"

private fun toolText(tool: AiTool) = when (tool) {
    AiTool.ClaudeCode -> "Claude"
    AiTool.Codex -> "Codex"
    AiTool.Unknown -> null
}

const val ASK = "ai-ask"
const val ASK_SEND = "ai-ask-send"

/** AI 큰 화면. 위는 세션 카드(답할 질문이 있으면 질문), 아래는 GitHub/GitLab 숫자 */
@Composable
fun AiBig(
    state: AiScreenState,
    now: Long,
    onTab: (ForgeTab) -> Unit,
    modifier: Modifier = Modifier,
    onPick: (question: String, label: String) -> Unit = { _, _ -> },
    onSend: () -> Unit = {},
) {
    Track("ai-big")
    Column(modifier.fillMaxSize()) {
        BoxWithConstraints(Modifier.weight(1f).fillMaxWidth().alpha(if (state.dimmed) DIM else 1f)) {
            val ask = state.ask
            if (ask != null) {
                AskPanel(ask, enabled = !state.dimmed, onPick, onSend)
            } else if (state.sessions.isEmpty()) {
                if (state.busy != null) {
                    Text(
                        "실행 중인 AI 세션이 없습니다",
                        color = Palette.muted,
                        fontSize = fit(15.dp),
                        textAlign = TextAlign.Center,
                        modifier = Modifier.align(Alignment.Center),
                    )
                }
            } else {
                Sessions(state, now, maxHeight)
            }
        }
        Spacer(Modifier.height(10.dp))
        ForgeBar(state, onTab)
    }
}

/**
 * 작업 중과 답변 대기는 판 너비 전체(높이 1.3u), 나머지는 반 너비 둘씩(높이 u).
 * u 는 76dp 를 넘지 않고, 다 넣으려면 56dp 아래가 될 때는 56dp 로 두고 민다.
 */
/** 세션 칸 높이의 상한과 작업 중 칸의 배수 */
private const val MAX_UNIT = 76f
private const val ACTIVE_RATIO = 1.3f

@Composable
private fun Sessions(state: AiScreenState, now: Long, height: Dp) {
    val active = state.sessions.filter { it.active() }
    val rest = state.sessions.filterNot { it.active() }
    val rows = active.size * ACTIVE_RATIO + ceil(rest.size / 2f)
    val count = active.size + ceil(rest.size / 2f)
    val unit = min(MAX_UNIT, (height.value - (count - 1) * GAP.value) / rows).coerceAtLeast(MIN_UNIT)
    val highlight = state.alert?.sessionId
    val scroll = rememberScrollState()
    Box(Modifier.fillMaxSize()) {
    Column(Modifier.fillMaxSize().verticalScroll(scroll), verticalArrangement = Arrangement.spacedBy(GAP)) {
        active.forEach { SessionCard(it, now, it.id == highlight, big = true, Modifier.fillMaxWidth().height((unit * ACTIVE_RATIO).dp)) }
        rest.chunked(2).forEach { pair ->
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(GAP)) {
                pair.forEach { SessionCard(it, now, it.id == highlight, big = false, Modifier.weight(1f).height(unit.dp)) }
                if (pair.size == 1) Spacer(Modifier.weight(1f))
            }
        }
    }
    // 아래로 더 있으면 끝을 판 색으로 흐리게 사라지게 해, 잘린 것이 아니라 밀어 볼 수 있다는 것을 알린다.
    if (scroll.canScrollForward) {
        Box(
            Modifier
                .align(Alignment.BottomCenter)
                .fillMaxWidth()
                .height(36.dp)
                .background(Brush.verticalGradient(listOf(Color.Transparent, Palette.panel))),
        )
    }
    }
}

@Composable
private fun SessionCard(session: AiSession, now: Long, highlight: Boolean, big: Boolean, modifier: Modifier) {
    val shape = RoundedCornerShape(if (big) 20.dp else 16.dp)
    val (background, edge) = when (session.state) {
        AiState.Working -> Palette.hot to Palette.accent.copy(alpha = 0.35f)
        AiState.Waiting -> Palette.waiting.copy(alpha = 0.16f).compositeOver(Palette.card) to Palette.waiting.copy(alpha = 0.6f)
        else -> Palette.card to Color.Transparent
    }
    Column(
        modifier
            .clip(shape)
            .background(background)
            .border(if (highlight) 2.dp else 1.dp, if (highlight) Palette.accent else edge, shape)
            .padding(horizontal = 14.dp, vertical = if (big) 12.dp else 8.dp)
            .alpha(if (session.open) 1f else 0.6f),
        verticalArrangement = Arrangement.Center,
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(
                session.title,
                color = Palette.ink,
                fontSize = fit(if (big) 16.dp else 14.dp),
                fontWeight = FontWeight.SemiBold,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f),
            )
            Text(elapsedText(now, session.since), color = Palette.muted, fontSize = fit(12.dp), maxLines = 1)
        }
        Row(Modifier.padding(top = 2.dp), verticalAlignment = Alignment.CenterVertically) {
            toolText(session.tool)?.let {
                Text(
                    it,
                    color = Palette.muted,
                    fontSize = fit(10.dp),
                    maxLines = 1,
                    modifier = Modifier
                        .padding(end = 6.dp)
                        .clip(RoundedCornerShape(6.dp))
                        .background(Palette.side)
                        .padding(horizontal = 5.dp, vertical = 1.dp),
                )
            }
            Text(
                listOf(stateText(session.state), session.project).filter { it.isNotEmpty() }.joinToString(", "),
                color = if (session.state == AiState.Waiting) Palette.waiting else Palette.muted,
                fontSize = fit(if (big) 13.dp else 12.dp),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

/** 클로드 선택지 질문. 고른 뒤 보내기를 누르면 컴퓨터의 클로드가 그 답으로 이어 간다. */
@Composable
private fun AskPanel(view: AskView, enabled: Boolean, onPick: (String, String) -> Unit, onSend: () -> Unit) {
    val scroll = rememberScrollState()
    Column(Modifier.fillMaxSize().testTag(ASK)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(
                "질문",
                color = Palette.ground,
                fontSize = fit(12.dp),
                fontWeight = FontWeight.Bold,
                maxLines = 1,
                modifier = Modifier.clip(RoundedCornerShape(8.dp)).background(Palette.waiting).padding(horizontal = 8.dp, vertical = 3.dp),
            )
            Spacer(Modifier.width(8.dp))
            Text(
                view.title,
                color = Palette.muted,
                fontSize = fit(13.dp),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f),
            )
        }
        Spacer(Modifier.height(10.dp))
        Box(Modifier.weight(1f).fillMaxWidth()) {
            Column(Modifier.fillMaxSize().verticalScroll(scroll), verticalArrangement = Arrangement.spacedBy(16.dp)) {
                view.ask.questions.forEach { question ->
                    Question(question, view.picks[question.question].orEmpty(), enabled && !view.sending, onPick)
                }
            }
            if (scroll.canScrollForward) {
                Box(
                    Modifier
                        .align(Alignment.BottomCenter)
                        .fillMaxWidth()
                        .height(28.dp)
                        .background(Brush.verticalGradient(listOf(Color.Transparent, Palette.panel))),
                )
            }
        }
        view.error?.let {
            Text(it, color = Palette.waiting, fontSize = fit(13.dp), maxLines = 2, modifier = Modifier.padding(top = 8.dp))
        }
        val can = enabled && view.ready && !view.sending
        Box(
            Modifier
                .padding(top = 10.dp)
                .fillMaxWidth()
                .height(48.dp)
                .clip(RoundedCornerShape(16.dp))
                .background(Palette.accent)
                .alpha(if (can) 1f else 0.45f)
                .clickable(enabled = can, role = Role.Button, onClick = onSend)
                .testTag(ASK_SEND),
            contentAlignment = Alignment.Center,
        ) {
            Text(
                if (view.sending) "보내는 중" else "보내기",
                color = Palette.panel,
                fontSize = fit(15.dp),
                fontWeight = FontWeight.SemiBold,
                maxLines = 1,
            )
        }
    }
}

@Composable
private fun Question(question: AiQuestion, picked: Set<String>, enabled: Boolean, onPick: (String, String) -> Unit) {
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        val note = listOf(question.header, if (question.multi) "여러 개 고르기" else "").filter { it.isNotEmpty() }.joinToString(", ")
        if (note.isNotEmpty()) Text(note, color = Palette.muted, fontSize = fit(12.dp), maxLines = 1, overflow = TextOverflow.Ellipsis)
        Text(question.question, color = Palette.ink, fontSize = fit(16.dp), fontWeight = FontWeight.SemiBold)
        question.options.forEach { option ->
            val on = option.label in picked
            val shape = RoundedCornerShape(14.dp)
            Row(
                Modifier
                    .fillMaxWidth()
                    .clip(shape)
                    .background(if (on) Palette.accent.copy(alpha = 0.14f).compositeOver(Palette.card) else Palette.card)
                    .border(if (on) 1.5.dp else 1.dp, if (on) Palette.accent else Color.Transparent, shape)
                    .semantics { selected = on }
                    .clickable(enabled = enabled, role = if (question.multi) Role.Checkbox else Role.RadioButton) {
                        onPick(question.question, option.label)
                    }
                    .padding(horizontal = 12.dp, vertical = 10.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Mark(on, question.multi)
                Spacer(Modifier.width(10.dp))
                Column(Modifier.weight(1f)) {
                    Text(option.label, color = Palette.ink, fontSize = fit(15.dp), fontWeight = FontWeight.Medium)
                    if (option.description.isNotEmpty() && option.description != option.label) {
                        Text(option.description, color = Palette.muted, fontSize = fit(12.dp), maxLines = 3, overflow = TextOverflow.Ellipsis)
                    }
                }
            }
        }
    }
}

/** 하나 고르기는 동그라미, 여러 개 고르기는 네모 */
@Composable
private fun Mark(on: Boolean, multi: Boolean) {
    val shape = if (multi) RoundedCornerShape(5.dp) else CircleShape
    Box(
        Modifier
            .size(20.dp)
            .clip(shape)
            .background(if (on) Palette.accent else Color.Transparent)
            .border(1.5.dp, if (on) Palette.accent else Palette.muted, shape),
        contentAlignment = Alignment.Center,
    ) {
        if (on) Text("✓", color = Palette.panel, fontSize = fit(12.dp), fontWeight = FontWeight.Bold)
    }
}

private fun Color.compositeOver(under: Color): Color {
    val a = alpha
    return Color(red * a + under.red * (1 - a), green * a + under.green * (1 - a), blue * a + under.blue * (1 - a), 1f)
}

/** 아래 줄: GitHub/GitLab 고르기와 검토, 내 요청, 알림 수 */
@Composable
private fun ForgeBar(state: AiScreenState, onTab: (ForgeTab) -> Unit) {
    Row(
        Modifier.fillMaxWidth().height(64.dp).clip(RoundedCornerShape(18.dp)).background(Palette.card).padding(horizontal = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Row(Modifier.clip(RoundedCornerShape(14.dp)).background(Palette.side).padding(3.dp)) {
            ForgeTab.entries.forEach { tab ->
                val on = tab == state.tab
                Text(
                    tab.name,
                    color = if (on) Palette.panel else Palette.ink,
                    fontSize = fit(13.dp),
                    fontWeight = if (on) FontWeight.SemiBold else FontWeight.Normal,
                    maxLines = 1,
                    modifier = Modifier
                        .clip(RoundedCornerShape(11.dp))
                        .background(if (on) Palette.accent else Color.Transparent)
                        .clickable { onTab(tab) }
                        .padding(horizontal = 12.dp, vertical = 8.dp),
                )
            }
        }
        Box(Modifier.weight(1f).alpha(if (state.dimmed) DIM else 1f), contentAlignment = Alignment.Center) {
            val counts = state.counts
            if (counts?.state == ForgeState.Ok) {
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceEvenly) {
                    Count("${counts.reviews}", "검토")
                    Count("${counts.mine}", "내 요청")
                    Count(noticeText(counts.notices), "알림")
                }
            } else {
                val tool = if (state.tab == ForgeTab.GitHub) "gh" else "glab"
                Text(
                    when (counts?.state) {
                        ForgeState.Missing -> "$tool 가 설치되어 있지 않습니다"
                        ForgeState.SignedOut -> "$tool auth login 으로 로그인하세요"
                        ForgeState.Failed -> "불러오지 못했습니다"
                        else -> "-"
                    },
                    color = Palette.muted,
                    fontSize = fit(13.dp),
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                    textAlign = TextAlign.Center,
                    modifier = Modifier.padding(horizontal = 8.dp),
                )
            }
        }
    }
}

@Composable
private fun Count(value: String, label: String) {
    Column(horizontalAlignment = Alignment.CenterHorizontally) {
        Text(value, color = Palette.ink, fontSize = fit(20.dp), fontWeight = FontWeight.Medium, maxLines = 1)
        Text(label, color = Palette.muted, fontSize = fit(11.dp), maxLines = 1)
    }
}

/** 마지막으로 출렁인 알림 번호. 화면 틀 바깥(앱 화면)에 두어 쉬는 동안 틀이 빠져도 남는다. */
val LocalPulsed = staticCompositionLocalOf<MutableState<Long?>> { mutableStateOf(null) }

/** 화면 위쪽 가운데로 내려오는 알림 띠. 알림이 있는 동안(4초) 보인다. 늦게 온 알림은 띄우지 않는다. */
@Composable
fun AlertBanner(state: AiScreenState, modifier: Modifier = Modifier) {
    val alert = state.alert?.takeIf { !state.alertLate }
    // 사라지는 동안에도 마지막 내용을 그린다.
    var last by remember { mutableStateOf<AiAlert?>(null) }
    if (alert != null) last = alert
    AnimatedVisibility(
        visible = alert != null,
        modifier = modifier,
        enter = slideInVertically(tween(320)) { -it } + fadeIn(tween(200)),
        exit = slideOutVertically(tween(260)) { -it } + fadeOut(tween(200)),
    ) {
        val shown = last ?: return@AnimatedVisibility
        val waiting = shown.kind == AlertKind.Waiting
        Row(
            Modifier
                .padding(top = 10.dp)
                .clip(RoundedCornerShape(24.dp))
                .background(if (waiting) Palette.waiting else Palette.accent)
                .padding(start = 8.dp, end = 18.dp, top = 8.dp, bottom = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Box(Modifier.size(26.dp).clip(CircleShape).background(Palette.ground.copy(alpha = 0.25f)), contentAlignment = Alignment.Center) {
                Text(if (waiting) "!" else "✓", color = Palette.ground, fontSize = fit(14.dp), fontWeight = FontWeight.Bold)
            }
            Spacer(Modifier.width(10.dp))
            Text(alertText(shown.kind), color = Palette.ground, fontSize = fit(14.dp), fontWeight = FontWeight.Bold, maxLines = 1)
            Spacer(Modifier.width(8.dp))
            Text(
                shown.title,
                color = Palette.ground,
                fontSize = fit(14.dp),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.widthIn(max = 280.dp),
            )
        }
    }
}

/** 알림 카드. 반전 색 판이 왼쪽 위에서 동그랗게 퍼지며 칸을 덮는다. */
@Composable
private fun AlertCard(alert: AiAlert) {
    val reveal = remember(alert.id) { Animatable(0f) }
    LaunchedEffect(alert.id) { reveal.animateTo(1f, tween(450, easing = CubicBezierEasing(0.2f, 0.9f, 0.2f, 1f))) }
    Column(
        Modifier
            .fillMaxSize()
            .clip(CircleReveal(reveal.value))
            .background(Palette.ink)
            .padding(horizontal = 14.dp, vertical = 10.dp),
        verticalArrangement = Arrangement.Center,
    ) {
        Text(alert.title, color = Palette.ground, fontSize = fit(17.dp), fontWeight = FontWeight.Bold, maxLines = 1, overflow = TextOverflow.Ellipsis)
        Text(alertText(alert.kind), color = Palette.ground, fontSize = fit(13.dp), maxLines = 1)
    }
}

/** 왼쪽 위(24, 24)를 중심으로 `progress`(0~1)만큼 퍼진 원. 1이면 판 전체를 덮는다. */
private class CircleReveal(private val progress: Float) : Shape {
    override fun createOutline(size: Size, layoutDirection: LayoutDirection, density: Density): Outline {
        val start = with(density) { 24.dp.toPx() }
        val far = kotlin.math.hypot(size.width - start, size.height - start) + start
        val radius = far * progress
        return Outline.Generic(Path().apply { addOval(Rect(Offset(start, start), radius)) })
    }
}

/**
 * AI 작은 칸. "AI n 작업 중", 일이 있으면 hot 바탕, 답변 대기가 있으면 주황 점.
 * 알림이 오면 살짝 커졌다 돌아오고 4초 동안 제목과 바뀐 상태를 보인다.
 */
@Composable
fun AiTile(state: AiScreenState, modifier: Modifier) {
    Track("ai-tile")
    val pulse = remember { Animatable(1f) }
    val alert = state.alert
    val pulsed = LocalPulsed.current
    LaunchedEffect(alert?.id) {
        // 같은 알림으로는 한 번만 출렁인다. 쉬고 깨어 칸이 새로 구성되어도 다시 출렁이지 않는다.
        if (alert != null && pulsed.value != alert.id) {
            pulsed.value = alert.id
            pulse.animateTo(1.06f, tween(140))
            pulse.animateTo(1f, tween(220))
        }
    }
    val busy = state.busy ?: 0
    BoxWithConstraints(
        modifier
            .scale(pulse.value)
            .clip(RoundedCornerShape(20.dp))
            .background(if (busy > 0 || alert != null) Palette.hot else Palette.side),
    ) {
        if (alert != null) {
            AlertCard(alert)
        } else {
            val count = state.busy?.toString() ?: "-"
            MiniTile(
                Modifier.fillMaxSize().alpha(if (state.dimmed) DIM else 1f),
                background = Color.Transparent,
                first = { size ->
                    Text("AI", color = Palette.ink, fontSize = fit((MiniSize.MARK * size.scale).dp), fontWeight = FontWeight.Medium, letterSpacing = (-0.02).em, maxLines = 1)
                },
                second = { size ->
                    Row(verticalAlignment = Alignment.Bottom) {
                        MiniNum(count, null, size)
                        Spacer(Modifier.width(6.dp))
                        MiniLabel("작업 중")
                    }
                },
            )
            if (state.waiting) {
                Box(Modifier.align(Alignment.TopEnd).padding(top = 12.dp, end = 14.dp).size(7.dp).clip(CircleShape).background(Palette.waiting))
            }
        }
    }
}

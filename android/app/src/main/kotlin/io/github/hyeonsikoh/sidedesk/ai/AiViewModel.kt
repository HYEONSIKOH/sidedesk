package io.github.hyeonsikoh.sidedesk.ai

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import io.github.hyeonsikoh.sidedesk.link.AiAlert
import io.github.hyeonsikoh.sidedesk.link.AiAsk
import io.github.hyeonsikoh.sidedesk.link.AnswerAsk
import io.github.hyeonsikoh.sidedesk.link.LinkOwner
import io.github.hyeonsikoh.sidedesk.link.AiSession
import io.github.hyeonsikoh.sidedesk.link.AiState
import io.github.hyeonsikoh.sidedesk.link.ComputerLink
import io.github.hyeonsikoh.sidedesk.link.Forge
import io.github.hyeonsikoh.sidedesk.link.ForgeCounts
import io.github.hyeonsikoh.sidedesk.link.LinkState
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

enum class ForgeTab { GitHub, GitLab }

data class AiScreenState(
    /** 작업 중과 답변 대기 먼저, 그다음 끝남과 알 수 없음. 같은 무리 안에서는 최근 것 먼저 */
    val sessions: List<AiSession> = emptyList(),
    /** 작은 칸 숫자(작업 중 + 답변 대기). 받은 적 없으면 null */
    val busy: Int? = null,
    val waiting: Boolean = false,
    val forge: Forge? = null,
    val tab: ForgeTab = ForgeTab.GitHub,
    /** 지금 띄운 알림. 4초 뒤 사라진다 */
    val alert: AiAlert? = null,
    /** 지금 알림이 30초 넘게 늦게 왔는지. 늦은 알림은 울리지도 깨우지도 않는다. */
    val alertLate: Boolean = false,
    val dimmed: Boolean = false,
    /** 폰에서 답할 클로드 질문. 여럿이면 목록 맨 위 세션 것 */
    val ask: AskView? = null,
) {
    val counts: ForgeCounts? get() = forge?.let { if (tab == ForgeTab.GitHub) it.github else it.gitlab }
}

/**
 * 답할 질문과 지금까지 고른 것. picks 는 질문 글 → 고른 선택지.
 * sending 이면 답을 보내고 결과를 기다리는 중, error 는 마지막 실패 이유.
 */
data class AskView(
    val ask: AiAsk,
    val title: String,
    val picks: Map<String, Set<String>> = emptyMap(),
    val sending: Boolean = false,
    val error: String? = null,
) {
    /** 모든 질문에 하나 이상 골랐는지 */
    val ready: Boolean get() = ask.questions.all { picks[it.question].orEmpty().isNotEmpty() }
}

/** 작업 중과 답변 대기는 큰 카드, 나머지는 작은 카드 */
fun AiSession.active() = state == AiState.Working || state == AiState.Waiting

class AiViewModel(
    private val link: ComputerLink,
    private val buzzer: Buzzer,
    /** 명령 번호. 앱을 다시 켜도 겹치지 않아야 한다. */
    private val newCommandId: () -> Long = { 0L },
    private val now: () -> Long = System::currentTimeMillis,
) : ViewModel() {
    private val _state = MutableStateFlow(AiScreenState())
    val state: StateFlow<AiScreenState> = _state.asStateFlow()

    private var lastBuzz = Long.MIN_VALUE / 2
    private var clearing: Job? = null

    /** 이미 답을 넘긴 질문. 컴퓨터가 거둘 때까지 다시 보이지 않는다. */
    private val answered = mutableSetOf<String>()

    /** 결과를 기다리는 답 명령 번호 → 질문 묶음 id */
    private val waitingAnswers = mutableMapOf<Long, String>()

    init {
        viewModelScope.launch {
            link.sessions.collect { list ->
                if (list == null) return@collect
                _state.update {
                    it.copy(
                        sessions = sorted(list),
                        busy = list.count(AiSession::active),
                        waiting = list.any { session -> session.state == AiState.Waiting },
                        ask = nextAsk(sorted(list), it.ask),
                    )
                }
            }
        }
        viewModelScope.launch {
            link.results.collect { result ->
                val id = waitingAnswers.remove(result.commandId) ?: return@collect
                if (result.ok) {
                    answered += id
                    _state.update { it.copy(ask = nextAsk(it.sessions, null)) }
                } else {
                    _state.update {
                        val ask = it.ask
                        if (ask?.ask?.id == id) it.copy(ask = ask.copy(sending = false, error = result.reason)) else it
                    }
                }
            }
        }
        viewModelScope.launch { link.forge.collect { forge -> if (forge != null) _state.update { it.copy(forge = forge) } } }
        viewModelScope.launch {
            link.state.collect { link -> _state.update { it.copy(dimmed = link !is LinkState.Connected) } }
        }
        // 화면과 상관없이 처음부터 모은다. 알림 흐름은 다시 보내 주지 않으므로 늦게 모으면 사라진다.
        viewModelScope.launch { link.alerts.collect(::show) }
    }

    fun selectTab(tab: ForgeTab) = _state.update { it.copy(tab = tab) }

    /** 선택지를 누른다. 하나만 고르는 질문은 바꾸고, 여러 개 고르는 질문은 넣고 뺀다. */
    fun pick(question: String, label: String) = _state.update { state ->
        val view = state.ask ?: return@update state
        if (view.sending) return@update state
        val asked = view.ask.questions.firstOrNull { it.question == question } ?: return@update state
        if (asked.options.none { it.label == label }) return@update state
        val now = view.picks[question].orEmpty()
        val next = when {
            !asked.multi -> setOf(label)
            label in now -> now - label
            else -> now + label
        }
        state.copy(ask = view.copy(picks = view.picks + (question to next), error = null))
    }

    /** 고른 답을 보낸다. 모든 질문에 골라야 보낸다. */
    fun send() {
        val view = _state.value.ask ?: return
        if (view.sending || !view.ready) return
        buzzer.tap()
        val command = AnswerAsk(
            newCommandId(),
            view.ask.id,
            view.ask.questions.map { q ->
                // 고른 순서가 아니라 선택지 순서로 보낸다.
                q.question to q.options.map { it.label }.filter { it in view.picks[q.question].orEmpty() }
            },
        )
        waitingAnswers[command.commandId] = view.ask.id
        _state.update { it.copy(ask = view.copy(sending = true, error = null)) }
        link.send(command)
        viewModelScope.launch {
            delay(LinkOwner.KILL_LIMIT_MILLIS)
            link.giveUp(command.commandId)
        }
    }

    /** 맨 위 세션의 답할 질문. 같은 질문이면 고른 것을 이어 간다. */
    private fun nextAsk(sessions: List<AiSession>, current: AskView?): AskView? {
        answered.retainAll(sessions.mapNotNull { it.ask?.id }.toSet())
        val session = sessions.firstOrNull { it.ask != null && it.ask.id !in answered } ?: return null
        val ask = session.ask ?: return null
        return if (current?.ask?.id == ask.id) current.copy(ask = ask, title = session.title) else AskView(ask, session.title)
    }

    /** 화면은 넘기지 않는다. 4초 동안 보이고, 늦게 온 알림은 깨우지 않는다. */
    private fun show(alert: AiAlert) {
        val time = now()
        val late = time - alert.at > LATE_MILLIS
        if (!late && time - lastBuzz >= QUIET_MILLIS) {
            buzzer.buzz(alert.kind)
            lastBuzz = time
        }
        _state.update { it.copy(alert = alert, alertLate = late) }
        clearing?.cancel()
        clearing = viewModelScope.launch {
            delay(SHOW_MILLIS)
            _state.update { if (it.alert == alert) it.copy(alert = null) else it }
        }
    }

    private fun sorted(list: List<AiSession>) =
        list.sortedWith(compareBy<AiSession> { !it.active() }.thenByDescending { it.since })

    companion object {
        const val SHOW_MILLIS = 4_000L
        const val LATE_MILLIS = 30_000L
        const val QUIET_MILLIS = 2_000L
    }
}

/** 컴퓨터는 알림을 50 개까지만 센다. 50 이면 그보다 많을 수 있다. */
const val NOTICE_CAP = 50

fun noticeText(count: Int) = if (count >= NOTICE_CAP) "$NOTICE_CAP+" else "$count"

/** 지난 시간 글자. 1분 안은 "지금", 그다음 "12분", "7시간 4분", "1일 16시간" */
fun elapsedText(now: Long, since: Long): String {
    val minutes = (now - since).coerceAtLeast(0) / 60_000
    val hours = minutes / 60
    val days = hours / 24
    return when {
        minutes < 1 -> "지금"
        hours < 1 -> "${minutes}분"
        days < 1 -> if (minutes % 60 == 0L) "${hours}시간" else "${hours}시간 ${minutes % 60}분"
        else -> if (hours % 24 == 0L) "${days}일" else "${days}일 ${hours % 24}시간"
    }
}

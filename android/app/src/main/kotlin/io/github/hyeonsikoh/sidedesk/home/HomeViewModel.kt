package io.github.hyeonsikoh.sidedesk.home

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import io.github.hyeonsikoh.sidedesk.link.ComputerLink
import io.github.hyeonsikoh.sidedesk.link.LinkState
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.flatMapLatest
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.stateIn

data class HomeState(
    val computerName: String? = null,
    /** 끊겨서 마지막 값을 흐리게 보인다 */
    val dimmed: Boolean = false,
    val pairingCode: String? = null,
    val problem: String? = null,
    /** 블루투스를 쓸 수 없는 이유. USB 는 된다. */
    val notice: String? = null,
    /** 실패했거나 한동안 연결이 없어 '다시 연결'을 보인다. */
    val offline: Boolean = false,
    /** '다시 연결'을 누른 뒤 붙거나 기다림이 끝날 때까지 '다시 연결하는 중'을 보인다. */
    val retrying: Boolean = false,
    /** 폰에서 다시 연결해 볼 만한가. 등록 안 됨, 버전 다름은 컴퓨터에서 고쳐야 해서 거짓 */
    val canRetry: Boolean = true,
)

/** 연결이 이만큼 없으면 '다시 연결' 안내를 띄운다. */
const val OFFLINE_AFTER_MILLIS = 20_000L

@OptIn(ExperimentalCoroutinesApi::class)
class HomeViewModel(private val link: ComputerLink, offlineAfterMillis: Long = OFFLINE_AFTER_MILLIS) : ViewModel() {
    /** '다시 연결'을 누른 횟수. 누를 때마다 기다리는 시간을 새로 센다. */
    private val tries = MutableStateFlow(0)

    /** 붙었거나 번호 확인 중이 아닌 채로 offlineAfterMillis 가 지나면 true */
    private val longDown = combine(
        link.state.map { it !is LinkState.Connected && it !is LinkState.Pairing }.distinctUntilChanged(),
        tries,
    ) { down, _ -> down }
        .flatMapLatest { down ->
            if (!down) flowOf(false) else flow {
                emit(false)
                delay(offlineAfterMillis)
                emit(true)
            }
        }

    /** 누른 뒤 offlineAfterMillis 동안 true. 붙으면 위 state 에서 거짓으로 본다. */
    private val retryWindow = tries.flatMapLatest { count ->
        if (count == 0) flowOf(false) else flow {
            emit(true)
            delay(offlineAfterMillis)
            emit(false)
        }
    }

    val state: StateFlow<HomeState> = combine(link.state, link.bluetoothProblem, longDown, retryWindow) { state, problem, down, retry ->
        val up = state is LinkState.Connected || state is LinkState.Pairing
        val retrying = retry && !up && state !is LinkState.Failed
        toHome(state).copy(notice = problem, offline = !retrying && (down || state is LinkState.Failed), retrying = retrying)
    }.stateIn(
        viewModelScope,
        SharingStarted.Eagerly,
        toHome(link.state.value).copy(notice = link.bluetoothProblem.value),
    )

    fun answer(same: Boolean) = link.answer(same)

    fun reconnect() {
        tries.value += 1
        link.reconnect()
    }

    private fun toHome(link: LinkState) = when (link) {
        LinkState.Waiting -> HomeState()
        is LinkState.Pairing -> HomeState(pairingCode = link.code)
        is LinkState.Connected -> HomeState(computerName = link.computerName)
        is LinkState.Lost -> HomeState(computerName = link.computerName, dimmed = true)
        is LinkState.Failed -> HomeState(problem = link.reason, canRetry = link.retry)
    }
}

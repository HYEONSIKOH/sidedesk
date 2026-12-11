package io.github.hyeonsikoh.sidedesk.home

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import io.github.hyeonsikoh.sidedesk.link.ComputerLink
import io.github.hyeonsikoh.sidedesk.link.LinkState
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.delay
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
)

/** 연결이 이만큼 없으면 '다시 연결' 안내를 띄운다. */
const val OFFLINE_AFTER_MILLIS = 20_000L

@OptIn(ExperimentalCoroutinesApi::class)
class HomeViewModel(private val link: ComputerLink, offlineAfterMillis: Long = OFFLINE_AFTER_MILLIS) : ViewModel() {
    /** 붙었거나 번호 확인 중이 아닌 채로 offlineAfterMillis 가 지나면 true */
    private val longDown = link.state
        .map { it !is LinkState.Connected && it !is LinkState.Pairing }
        .distinctUntilChanged()
        .flatMapLatest { down ->
            if (!down) flowOf(false) else flow {
                emit(false)
                delay(offlineAfterMillis)
                emit(true)
            }
        }

    val state: StateFlow<HomeState> = combine(link.state, link.bluetoothProblem, longDown) { state, problem, down ->
        toHome(state).copy(notice = problem, offline = down || state is LinkState.Failed)
    }.stateIn(
        viewModelScope,
        SharingStarted.Eagerly,
        toHome(link.state.value).copy(notice = link.bluetoothProblem.value),
    )

    fun answer(same: Boolean) = link.answer(same)

    fun reconnect() = link.reconnect()

    private fun toHome(link: LinkState) = when (link) {
        LinkState.Waiting -> HomeState()
        is LinkState.Pairing -> HomeState(pairingCode = link.code)
        is LinkState.Connected -> HomeState(computerName = link.computerName)
        is LinkState.Lost -> HomeState(computerName = link.computerName, dimmed = true)
        is LinkState.Failed -> HomeState(problem = link.reason)
    }
}

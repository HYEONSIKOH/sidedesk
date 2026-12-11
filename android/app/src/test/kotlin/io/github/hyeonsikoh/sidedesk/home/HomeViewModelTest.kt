package io.github.hyeonsikoh.sidedesk.home

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import io.github.hyeonsikoh.sidedesk.link.FakeLink
import io.github.hyeonsikoh.sidedesk.link.LinkState
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.setMain
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Test

@OptIn(ExperimentalCoroutinesApi::class)
class HomeViewModelTest {
    private val link = FakeLink()

    @Before
    fun setUp() = Dispatchers.setMain(UnconfinedTestDispatcher())

    @After
    fun tearDown() = Dispatchers.resetMain()

    @Test
    fun startsByWaiting() {
        assertEquals(HomeState(), HomeViewModel(link).state.value)
    }

    @Test
    fun showsTheLatestName() {
        val home = HomeViewModel(link)
        link.state.value = LinkState.Connected("a")
        link.state.value = LinkState.Connected("b")
        assertEquals(HomeState(computerName = "b"), home.state.value)
    }

    @Test
    fun showsAFailureAndRecovers() {
        val home = HomeViewModel(link)
        link.state.value = LinkState.Failed("열지 못함")
        assertEquals(HomeState(problem = "열지 못함", offline = true), home.state.value)
        link.state.value = LinkState.Waiting
        assertEquals(HomeState(), home.state.value)
    }

    @Test
    fun showsTheCodeAndPassesTheAnswer() {
        val home = HomeViewModel(link)
        link.state.value = LinkState.Pairing("123456")
        assertEquals(HomeState(pairingCode = "123456"), home.state.value)
        home.answer(true)
        assertEquals(listOf(true), link.answers)
    }

    @Test
    fun offersReconnectWhenNothingConnectsForAWhile() = runTest {
        Dispatchers.setMain(StandardTestDispatcher(testScheduler))
        val home = HomeViewModel(link, offlineAfterMillis = 20_000)
        runCurrent()
        assertEquals(false, home.state.value.offline)
        advanceTimeBy(19_000)
        assertEquals("20초 전에는 띄우지 않음", false, home.state.value.offline)
        advanceTimeBy(2_000)
        assertEquals(true, home.state.value.offline)
        link.state.value = LinkState.Connected("맥")
        runCurrent()
        assertEquals("붙으면 바로 내림", false, home.state.value.offline)
        home.reconnect()
        assertEquals(1, link.reconnects)
    }

    @Test
    fun showsRetryingAfterReconnectThenOffersItAgain() = runTest {
        Dispatchers.setMain(StandardTestDispatcher(testScheduler))
        val home = HomeViewModel(link, offlineAfterMillis = 20_000)
        link.state.value = LinkState.Failed("등록되지 않은 컴퓨터입니다")
        runCurrent()
        assertEquals(true, home.state.value.offline)
        home.reconnect()
        link.state.value = LinkState.Waiting
        runCurrent()
        assertEquals("누르면 바로 '다시 연결하는 중'", true, home.state.value.retrying)
        assertEquals(false, home.state.value.offline)
        advanceTimeBy(21_000)
        assertEquals(false, home.state.value.retrying)
        assertEquals("그래도 안 붙으면 다시 안내", true, home.state.value.offline)
    }

    @Test
    fun noReconnectButtonWhenTheComputerMustRegisterThePhone() {
        val home = HomeViewModel(link)
        link.state.value = LinkState.Failed("등록되지 않은 컴퓨터입니다", retry = false)
        assertEquals(true, home.state.value.offline)
        assertEquals(false, home.state.value.canRetry)
    }

    @Test
    fun dimsTheLastNameWhenLost() {
        val home = HomeViewModel(link)
        link.state.value = LinkState.Connected("맥")
        link.state.value = LinkState.Lost("맥")
        assertEquals(HomeState(computerName = "맥", dimmed = true), home.state.value)
    }
}

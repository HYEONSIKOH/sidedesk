package io.github.hyeonsikoh.sidedesk.link

import java.io.File
import java.nio.file.Files
import java.security.MessageDigest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class AppReceiverTest {
    private val dir: File = Files.createTempDirectory("update").toFile()
    private val installed = mutableListOf<File>()
    private var allowed = true
    private var foreign: String? = null
    private fun receiver() = AppReceiver(dir, "0.1.0", { allowed }, { foreign }, { installed += it })
    private val apk = ByteArray(100_000) { (it % 251).toByte() }
    private val sha = MessageDigest.getInstance("SHA-256").digest(apk)

    private fun AppReceiver.sendAll(from: Long = 0, step: Int = 40_000) {
        var at = from
        while (at < apk.size) {
            val end = minOf(apk.size.toLong(), at + step).toInt()
            val ack = chunk(at, apk.copyOfRange(at.toInt(), end))
            at = ack.received
            if (ack.step != AppReceiver.RECEIVING) return
        }
    }

    @Test
    fun receivesChecksAndOpensTheInstaller() {
        val app = receiver()
        assertEquals(AppAckInfo(0, AppReceiver.RECEIVING), app.offer("0.2.0", apk.size.toLong(), sha))
        app.sendAll()
        assertEquals(1, installed.size)
        assertTrue(installed[0].readBytes().contentEquals(apk))
    }

    @Test
    fun refusesOlderOrBrokenFiles() {
        val app = receiver()
        assertEquals(AppReceiver.REFUSED, app.offer("0.1.0", apk.size.toLong(), sha).step)
        val wrong = sha.copyOf().also { it[0] = (it[0] + 1).toByte() }
        assertEquals(AppReceiver.RECEIVING, app.offer("0.2.0", apk.size.toLong(), wrong).step)
        app.sendAll()
        assertTrue("해시가 틀리면 설치 창을 띄우지 않음", installed.isEmpty())
    }

    @Test
    fun resumesWhereItStopped() {
        val first = receiver()
        first.offer("0.2.0", apk.size.toLong(), sha)
        first.chunk(0, apk.copyOfRange(0, 40_000))
        // 다시 이어졌다. 같은 파일이면 받은 곳부터.
        val again = receiver()
        assertEquals(AppAckInfo(40_000, AppReceiver.RECEIVING), again.offer("0.2.0", apk.size.toLong(), sha))
        assertEquals("엉뚱한 자리는 받은 곳을 다시 알림", 40_000L, again.chunk(10, ByteArray(5)).received)
        again.sendAll(40_000)
        assertEquals(1, installed.size)
    }

    @Test
    fun asksForPermissionAndKeepsTheFile() {
        allowed = false
        val app = receiver()
        app.offer("0.2.0", apk.size.toLong(), sha)
        app.sendAll()
        assertTrue(installed.isEmpty())
        allowed = true
        val ack = receiver().offer("0.2.0", apk.size.toLong(), sha)
        assertEquals("허용한 뒤 다시 보내면 바로 설치 창", AppReceiver.INSTALLING, ack.step)
    }

    @Test
    fun refusesAnotherApp() {
        foreign = "SideDesk 가 아닌 앱이라 설치하지 않습니다"
        val app = receiver()
        app.offer("0.2.0", apk.size.toLong(), sha)
        var last = AppAckInfo(0, AppReceiver.RECEIVING)
        var at = 0
        while (at < apk.size && last.step == AppReceiver.RECEIVING) {
            last = app.chunk(at.toLong(), apk.copyOfRange(at, minOf(apk.size, at + 40_000)))
            at = last.received.toInt().takeIf { last.step == AppReceiver.RECEIVING } ?: apk.size
        }
        assertEquals(AppReceiver.REFUSED, last.step)
        assertEquals(foreign, last.reason)
        assertTrue("다른 앱이면 설치 창을 띄우지 않음", installed.isEmpty())
    }

    @Test
    fun comparesVersions() {
        assertTrue(AppReceiver.isNewer("0.2.0", "0.1.9"))
        assertFalse(AppReceiver.isNewer("0.1.0", "0.1.0"))
        assertFalse(AppReceiver.isNewer("x", "0.1.0"))
    }
}

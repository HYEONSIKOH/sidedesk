package io.github.hyeonsikoh.sidedesk.link

import java.io.File
import java.io.RandomAccessFile
import java.security.MessageDigest

/** 받은 만큼과 상태. step: 0 더 받음, 1 설치 창 띄움, 2 받지 않음 */
data class AppAckInfo(val received: Long, val step: Int, val reason: String = "")

/**
 * 컴퓨터가 보낸 새 폰 앱을 받아 모은다. 다 받으면 SHA-256 을 맞춰 보고 맞을 때만 설치 창을 띄운다.
 * 같은 파일(같은 해시)이 다시 오면 받은 곳부터 이어 받는다. 한 번에 한 파일만.
 */
class AppReceiver(
    private val dir: File,
    /** 지금 폰 앱 버전 */
    private val current: String,
    /** 이 출처의 앱 설치를 허용했나. 아니면 허용 화면을 띄우고 거짓 */
    private val canInstall: () -> Boolean,
    /** 받은 APK 가 이 앱(같은 패키지, 같은 서명)인가. 아니면 그 이유 */
    private val verify: (File) -> String? = { null },
    /** 설치 창을 띄운다 */
    private val install: (File) -> Unit,
) {
    private var size = 0L
    private var sha256 = ByteArray(0)

    private val file get() = File(dir, "SideDesk-update.apk")
    private val meta get() = File(dir, "SideDesk-update.sha256")

    @Synchronized
    fun offer(version: String, size: Long, sha256: ByteArray): AppAckInfo = guarded { offerNow(version, size, sha256) }

    @Synchronized
    fun chunk(offset: Long, data: ByteArray): AppAckInfo = guarded { chunkNow(offset, data) }

    /** 저장 공간이 모자라는 등 파일 오류는 연결을 끊지 않고 받지 않음으로 알린다. */
    private fun guarded(work: () -> AppAckInfo): AppAckInfo = try {
        work()
    } catch (error: java.io.IOException) {
        AppAckInfo(0, REFUSED, "폰에 저장하지 못했습니다(${error.message.orEmpty()})")
    }

    private fun offerNow(version: String, size: Long, sha256: ByteArray): AppAckInfo {
        if (sha256.size != 32 || size <= 0 || size > MAX_SIZE) return AppAckInfo(0, REFUSED, "보낸 폰 앱이 이상합니다")
        if (!isNewer(version, current)) return AppAckInfo(0, REFUSED, "폰 앱이 이미 $current 입니다")
        dir.mkdirs()
        // 같은 파일을 받던 중이면 이어 받고, 아니면 처음부터.
        val same = meta.isFile && meta.readBytes().contentEquals(sha256) && file.isFile && file.length() <= size
        if (!same) {
            file.delete()
            meta.writeBytes(sha256)
            file.writeBytes(ByteArray(0))
        }
        this.size = size
        this.sha256 = sha256
        return progress()
    }

    private fun chunkNow(offset: Long, data: ByteArray): AppAckInfo {
        if (size == 0L) return AppAckInfo(0, REFUSED, "보내기 알림을 먼저 받지 못했습니다")
        val have = file.length()
        // 받은 곳이 아니면 버리고 받은 곳부터 다시 달라고 한다.
        if (offset != have || have + data.size > size) return AppAckInfo(have, RECEIVING)
        RandomAccessFile(file, "rw").use { out ->
            out.seek(have)
            out.write(data)
        }
        return progress()
    }

    private fun progress(): AppAckInfo {
        val have = file.length()
        if (have < size) return AppAckInfo(have, RECEIVING)
        val digest = MessageDigest.getInstance("SHA-256")
        file.inputStream().use { input ->
            val buffer = ByteArray(64 * 1024)
            while (true) {
                val count = input.read(buffer)
                if (count < 0) break
                digest.update(buffer, 0, count)
            }
        }
        if (!digest.digest().contentEquals(sha256)) {
            file.delete()
            meta.delete()
            size = 0
            return AppAckInfo(0, REFUSED, "받은 폰 앱이 보낸 것과 다릅니다")
        }
        // 해시는 보낸 쪽이 정한 값이라, 이 앱이 맞는지(같은 패키지, 같은 서명)는 폰이 따로 본다.
        verify(file)?.let { reason ->
            file.delete()
            meta.delete()
            size = 0
            return AppAckInfo(0, REFUSED, reason)
        }
        if (!canInstall()) {
            // 파일은 남겨 두어, 허용한 뒤 다시 보내면 바로 설치 창을 띄운다.
            return AppAckInfo(have, REFUSED, "폰에서 SideDesk 의 앱 설치를 허용한 뒤 다시 보내세요")
        }
        install(file)
        return AppAckInfo(have, INSTALLING)
    }

    companion object {
        const val RECEIVING = 0
        const val INSTALLING = 1
        const val REFUSED = 2
        /** 폰 앱 크기 상한. 넘으면 받지 않는다. */
        const val MAX_SIZE = 200L * 1024 * 1024

        /** 숫자 점 버전 비교. 모르면 거짓 */
        fun isNewer(offered: String, current: String): Boolean {
            fun parts(text: String) = text.trim().removePrefix("v").split('.').map { it.toLongOrNull() }
            val a = parts(offered)
            val b = parts(current)
            if (offered.isBlank() || current.isBlank() || a.any { it == null } || b.any { it == null }) return false
            for (i in 0 until maxOf(a.size, b.size)) {
                val x = a.getOrNull(i) ?: 0
                val y = b.getOrNull(i) ?: 0
                if (x != y) return x > y
            }
            return false
        }
    }
}

package io.github.hyeonsikoh.sidedesk.link

import android.util.Log
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import uniffi.sidedesk_core.generateKeyPair
import java.io.File

class Identity(val privateKey: ByteArray, val publicKey: ByteArray)

/** 이 폰에 등록된 컴퓨터. id 는 공개 키 16진수, 이름은 연결됐을 때 컴퓨터가 알려 준 것 */
data class SavedComputer(val id: String, val name: String?)

/** 앱 전용 폴더에 이 폰의 키와 짝을 맺은 컴퓨터의 공개 키(와 이름)를 둔다. 한 줄에 `키` 또는 `키<탭>이름`. */
class KeyFiles(private val folder: File) {
    private val identityFile = File(folder, "identity.key")
    private val computersFile = File(folder, "computers.txt")
    private val _saved = MutableStateFlow<List<SavedComputer>>(emptyList())
    private var loaded = false

    /** 설정 화면이 보는 등록된 컴퓨터 목록 */
    val saved: StateFlow<List<SavedComputer>>
        get() {
            synchronized(this) { if (!loaded) refresh() }
            return _saved.asStateFlow()
        }

    @Synchronized
    fun identity(): Identity {
        val bytes = identityFile.takeIf { it.exists() }?.readBytes()
        if (bytes != null && bytes.size == KEY * 2) {
            return Identity(bytes.copyOfRange(0, KEY), bytes.copyOfRange(KEY, KEY * 2))
        }
        if (bytes != null) Log.w(TAG, "키 파일이 깨져 새로 만들고 짝 목록을 비움")
        val pair = generateKeyPair()
        write(identityFile, pair.privateKey + pair.publicKey)
        computersFile.delete()
        refresh()
        return Identity(pair.privateKey, pair.publicKey)
    }

    @Synchronized
    fun computers(): List<ByteArray> = lines().mapNotNull { decode(it.id) }

    @Synchronized
    fun trust(key: ByteArray) {
        val lines = lines()
        val id = encode(key)
        if (lines.any { it.id == id }) return
        save(lines + SavedComputer(id, null))
    }

    /** 연결된 컴퓨터가 알려 준 이름을 적는다. 목록에 없는 키는 더하지 않는다. */
    @Synchronized
    fun name(key: ByteArray, name: String) {
        val id = encode(key)
        val clean = name.replace('\t', ' ').replace('\n', ' ').trim().take(MAX_NAME).ifEmpty { return }
        val lines = lines()
        if (lines.none { it.id == id && it.name != clean }) return
        save(lines.map { if (it.id == id) it.copy(name = clean) else it })
    }

    /** 이 컴퓨터를 목록에서 뺀다. 다시 붙으려면 다시 등록해야 한다. */
    @Synchronized
    fun forget(id: String) {
        val lines = lines()
        if (lines.none { it.id == id }) return
        save(lines.filter { it.id != id })
    }

    private fun lines(): List<SavedComputer> {
        if (!computersFile.exists()) return emptyList()
        return computersFile.readLines().mapNotNull { line ->
            val parts = line.trim().split('\t', limit = 2)
            val id = parts[0].trim()
            if (decode(id) == null) null else SavedComputer(id, parts.getOrNull(1)?.trim()?.ifEmpty { null })
        }
    }

    private fun save(lines: List<SavedComputer>) {
        write(computersFile, lines.joinToString("") { (it.name?.let { name -> "${it.id}\t$name" } ?: it.id) + "\n" }.toByteArray())
        refresh()
    }

    private fun refresh() {
        loaded = true
        _saved.value = lines()
    }

    private fun write(file: File, bytes: ByteArray) {
        folder.mkdirs()
        val temporary = File(folder, file.name + ".tmp")
        temporary.writeBytes(bytes)
        if (!temporary.renameTo(file)) error("파일을 바꾸지 못함: ${file.name}")
    }

    companion object {
        private const val TAG = "SideDeskKeys"
        private const val KEY = 32
        private const val MAX_NAME = 64

        fun encode(key: ByteArray) = key.joinToString("") { "%02x".format(it) }

        private fun decode(text: String): ByteArray? {
            if (text.length != KEY * 2) return null
            return runCatching { ByteArray(KEY) { text.substring(it * 2, it * 2 + 2).toInt(16).toByte() } }.getOrNull()
        }
    }
}

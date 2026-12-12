package io.github.hyeonsikoh.sidedesk.link

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File
import java.nio.file.Files

class KeyFilesTest {
    private val folder: File = Files.createTempDirectory("keys").toFile()
    private val home = ByteArray(32) { 1 }
    private val office = ByteArray(32) { 2 }

    @Test
    fun remembersNamesAndForgetsOneComputer() {
        val keys = KeyFiles(folder)
        keys.trust(home)
        keys.trust(office)
        keys.trust(home)
        keys.name(office, "회사\t맥북")
        assertEquals(listOf(null, "회사 맥북"), keys.saved.value.map { it.name })

        // 다시 읽어도 키와 이름이 남는다(옛 형식 줄과 섞여도).
        val again = KeyFiles(folder)
        assertEquals(2, again.computers().size)
        assertEquals("회사 맥북", again.saved.value[1].name)

        again.forget(KeyFiles.encode(home))
        assertEquals(listOf(KeyFiles.encode(office)), again.saved.value.map { it.id })
        assertTrue(again.computers().single().contentEquals(office))
    }

    @Test
    fun doesNotAddAComputerByNamingIt() {
        val keys = KeyFiles(folder)
        keys.name(home, "집")
        keys.name(home, "   ")
        assertTrue(keys.saved.value.isEmpty())
    }
}

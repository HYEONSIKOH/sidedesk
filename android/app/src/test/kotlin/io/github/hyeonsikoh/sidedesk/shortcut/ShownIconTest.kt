package io.github.hyeonsikoh.sidedesk.shortcut

import org.junit.Assert.assertEquals
import org.junit.Test

class ShownIconTest {
    @Test
    fun mutedSoundShowsTheCrossedSpeaker() {
        assertEquals(MUTED, shownIcon("volume", on = true))
        assertEquals("volume", shownIcon("volume", on = false))
    }

    @Test
    fun otherIconsStayTheSame() {
        assertEquals("dnd", shownIcon("dnd", on = true))
        assertEquals("terminal", shownIcon("terminal", on = false))
    }
}

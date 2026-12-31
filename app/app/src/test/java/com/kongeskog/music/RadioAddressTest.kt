package com.kongeskog.music

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class RadioAddressTest {
    @Test
    fun normalisesAddresses() {
        assertEquals("https://music.example.org/stream", RadioAddress.normalise("music.example.org/stream"))
        assertEquals("http://192.168.1.10:8000/live", RadioAddress.normalise("http://192.168.1.10:8000/live"))
        assertNull(RadioAddress.normalise(""))
        assertNull(RadioAddress.normalise("not an address"))
        assertNull(RadioAddress.normalise("file:///tmp/x.mp3"))
    }
}

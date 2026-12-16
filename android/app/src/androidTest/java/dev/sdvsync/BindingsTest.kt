package dev.sdvsync

import androidx.test.ext.junit.runners.AndroidJUnit4
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class BindingsTest {
    @Test
    fun coreVersionMatchesCargo() {
        assertEquals("0.1.0", uniffi.sdv_sync_core.coreVersion())
    }
}

package dev.sdvsync.auth

import android.content.Context
import android.util.Base64
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.IOException
import java.security.KeyStoreException
import java.security.ProviderException
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith

/** Exercises TokenStore against the real Keystore. Never touches the network or Steam. */
@RunWith(AndroidJUnit4::class)
class TokenStoreTest {
    private lateinit var ctx: Context
    private lateinit var store: TokenStore

    private val user = "test_user"
    private val token = "eyJ0ZXN0IjoicmVmcmVzaC10b2tlbi1wbGFpbnRleHQifQ.sig-1234567890"

    @Before
    fun setUp() {
        ctx = InstrumentationRegistry.getInstrumentation().targetContext
        store = TokenStore(ctx)
        store.clear()
    }

    @After
    fun tearDown() {
        store.clear()
    }

    @Test
    fun save_then_load_roundtrip() {
        store.save(user, token)
        assertEquals(user to token, store.load())
        // A fresh instance (as after an app restart) reads the same values.
        assertEquals(user to token, TokenStore(ctx).load())
    }

    @Test
    fun clear_then_load_is_null() {
        store.save(user, token)
        store.clear()
        assertNull(store.load())
    }

    @Test
    fun broken_keystore_on_load_clears_and_returns_null() {
        store.save(user, token)
        for (failure in listOf<Exception>(ProviderException("keystore daemon died"), IOException("keystore load"), KeyStoreException("no keystore"))) {
            store.save(user, token)
            val broken = TokenStore(ctx) { throw failure }
            assertNull("$failure", broken.load())
            assertNull("stored session cleared after $failure", store.load())
        }
    }

    @Test
    fun broken_keystore_on_save_throws_TokenSaveException() {
        for (failure in listOf<Exception>(ProviderException("keystore daemon died"), IOException("keystore load"), KeyStoreException("no keystore"))) {
            try {
                TokenStore(ctx) { throw failure }.save(user, token)
                fail("expected TokenSaveException for $failure")
            } catch (e: TokenSaveException) {
                assertFalse("token in message", e.message.orEmpty().contains(token))
            }
        }
        assertNull(store.load())
    }

    @Test
    fun stored_pref_does_not_contain_plaintext_token() {
        store.save(user, token)
        val values = ctx.getSharedPreferences("auth", Context.MODE_PRIVATE).all.values.map { it.toString() }
        assertTrue("nothing stored", values.isNotEmpty())
        val b64 = Base64.encodeToString(token.toByteArray(), Base64.NO_WRAP)
        for (v in values) {
            assertFalse("plaintext token in prefs", v.contains(token))
            assertFalse("base64 token in prefs", v.contains(b64))
        }
    }
}

package dev.sdvsync.auth

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import java.io.IOException
import java.security.GeneralSecurityException
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * Stores the Steam username and refresh token. The token is encrypted with an
 * AES-256-GCM key that lives in the Android Keystore (alias `sdvsync_token`);
 * only its ciphertext and IV are written to SharedPreferences `auth`.
 * The Steam password is never stored.
 *
 * @param openKeyStore test-only: opens the Keystore (tests inject failures).
 */
class TokenStore(
    ctx: Context,
    private val openKeyStore: () -> KeyStore = { KeyStore.getInstance(ANDROID_KEYSTORE).apply { load(null) } },
) {
    private val prefs = ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE)

    /** @throws TokenSaveException if the Keystore or storage fails; nothing is half-saved. */
    fun save(user: String, token: String) {
        val ok = try {
            val cipher = Cipher.getInstance(TRANSFORMATION)
            cipher.init(Cipher.ENCRYPT_MODE, key())
            val ct = cipher.doFinal(token.toByteArray(Charsets.UTF_8))
            prefs.edit()
                .putString(KEY_USER, user)
                .putString(KEY_IV, b64(cipher.iv))
                .putString(KEY_CT, b64(ct))
                .commit()
        } catch (e: GeneralSecurityException) {
            throw TokenSaveException(e)
        } catch (e: IOException) {
            throw TokenSaveException(e)
        } catch (e: RuntimeException) {
            // ProviderException and friends from the Keystore daemon.
            throw TokenSaveException(e)
        }
        if (!ok) throw TokenSaveException(IOException("prefs commit failed"))
    }

    /** The saved (user, token), or null if nothing is saved or it can't be decrypted. */
    fun load(): Pair<String, String>? {
        val user = prefs.getString(KEY_USER, null) ?: return null
        val iv = prefs.getString(KEY_IV, null) ?: return null
        val ct = prefs.getString(KEY_CT, null) ?: return null
        return try {
            val key = existingKey() ?: throw GeneralSecurityException("keystore key missing")
            val cipher = Cipher.getInstance(TRANSFORMATION)
            cipher.init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(TAG_BITS, unb64(iv)))
            user to String(cipher.doFinal(unb64(ct)), Charsets.UTF_8)
        } catch (e: GeneralSecurityException) {
            // Key replaced or data tampered with (or KeyStoreException): the stored token is unusable.
            clear()
            null
        } catch (e: IOException) {
            // KeyStore.load failed.
            clear()
            null
        } catch (e: RuntimeException) {
            // ProviderException from the Keystore, IllegalArgumentException from bad Base64.
            clear()
            null
        }
    }

    fun clear() {
        prefs.edit().clear().commit()
    }

    private fun existingKey(): SecretKey? = openKeyStore().getKey(ALIAS, null) as SecretKey?

    private fun key(): SecretKey = existingKey() ?: KeyGenerator
        .getInstance(KeyProperties.KEY_ALGORITHM_AES, ANDROID_KEYSTORE)
        .apply {
            init(
                KeyGenParameterSpec.Builder(ALIAS, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                    .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                    .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                    .setKeySize(256)
                    .build(),
            )
        }
        .generateKey()

    private fun b64(bytes: ByteArray) = Base64.encodeToString(bytes, Base64.NO_WRAP)
    private fun unb64(s: String) = Base64.decode(s, Base64.NO_WRAP)

    private companion object {
        const val PREFS = "auth"
        const val ALIAS = "sdvsync_token"
        const val ANDROID_KEYSTORE = "AndroidKeyStore"
        const val TRANSFORMATION = "AES/GCM/NoPadding"
        const val TAG_BITS = 128
        const val KEY_USER = "user"
        const val KEY_IV = "iv"
        const val KEY_CT = "token_ct"
    }
}

/** The session couldn't be stored (Keystore or storage failure). Never carries the token. */
class TokenSaveException(cause: Throwable) : Exception("couldn't store the Steam session: $cause", cause)

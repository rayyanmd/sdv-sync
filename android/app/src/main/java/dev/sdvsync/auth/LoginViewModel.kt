package dev.sdvsync.auth

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.ViewModel
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.runBlocking
import uniffi.sdv_sync_core.CloudException
import uniffi.sdv_sync_core.GuardKind
import uniffi.sdv_sync_core.GuardPrompt
import uniffi.sdv_sync_core.InternalException
import uniffi.sdv_sync_core.SteamCloud

/**
 * Steam sign-in: restores a saved session from [TokenStore] or signs in with a
 * password, bridging Steam Guard code requests into the Compose dialog.
 * The password is never stored or logged; only the refresh token is saved.
 */
class LoginViewModel(private val tokens: TokenStore) : ViewModel() {
    /** Error or status text for the login screen; null when there is none. */
    var message by mutableStateOf<String?>(null)
        private set

    var busy by mutableStateOf(false)
        private set

    /** Steam username of the last successful sign-in. */
    var signedInUser by mutableStateOf<String?>(null)
        private set

    /** Non-null while Steam waits for a Guard code; the screen shows a dialog for it. */
    var guardKind by mutableStateOf<GuardKind?>(null)
        private set

    @Volatile
    private var pendingCode: CompletableDeferred<String?>? = null

    /** Rust calls this on a background thread and blocks it until the dialog answers. */
    private val guard = object : GuardPrompt {
        override fun askCode(kind: GuardKind): String? {
            val answer = CompletableDeferred<String?>()
            pendingCode = answer
            guardKind = kind
            val code = runBlocking { answer.await() }
            return code?.trim()?.takeIf { it.isNotEmpty() }
        }
    }

    /** Answers the open Guard prompt; null cancels the sign-in. */
    fun submitGuardCode(code: String?) {
        guardKind = null
        pendingCode?.complete(code)
        pendingCode = null
    }

    /** The saved session stopped working elsewhere (main screen): forget it and ask to sign in again. */
    fun sessionExpired() {
        tokens.clear()
        message = describeCloudError(CloudException.AuthExpired())
    }

    /** Signs in with the saved token, or returns null if there is none or it no longer works. */
    suspend fun restore(): SteamCloud? {
        val (user, token) = tokens.load() ?: return null
        busy = true
        return try {
            val cloud = SteamCloud.loginToken(user, token)
            if (!saveSession(user, cloud)) return null
            signedInUser = user
            message = null
            cloud
        } catch (e: CloudException) {
            if (e is CloudException.AuthExpired) tokens.clear()
            message = describeCloudError(e)
            null
        } catch (e: InternalException) {
            message = internalError(e)
            null
        } finally {
            busy = false
        }
    }

    suspend fun login(user: String, pass: String): SteamCloud? {
        busy = true
        message = null
        return try {
            val cloud = SteamCloud.loginPassword(user, pass, guard)
            if (!saveSession(user, cloud)) return null
            signedInUser = user
            cloud
        } catch (e: CloudException) {
            message = describeCloudError(e)
            null
        } catch (e: InternalException) {
            message = internalError(e)
            null
        } finally {
            // Never leave the Rust callback thread blocked (e.g. if this coroutine is cancelled).
            submitGuardCode(null)
            busy = false
        }
    }

    /**
     * Stores the session's refresh token. On a Keystore/storage failure shows the
     * error, closes [cloud] and returns false: a session that can't be stored
     * would be lost on the next start.
     */
    private fun saveSession(user: String, cloud: SteamCloud): Boolean =
        try {
            tokens.save(user, cloud.refreshToken())
            true
        } catch (e: TokenSaveException) {
            message = tokenSaveError(e)
            cloud.close()
            false
        }

    /** A Rust panic surfaced by UniFFI: show it instead of crashing the app. */
    private fun internalError(e: InternalException) = "Internal error, please report it: ${e.message}"
}

/** User-facing text for a session that couldn't be stored (never includes the token). */
fun tokenSaveError(e: TokenSaveException) = "Couldn't store the Steam session on this phone. Try again. (${e.cause})"

/** User-facing text for a Steam error. */
fun describeCloudError(e: CloudException): String = when (e) {
    is CloudException.AuthExpired -> "Steam session expired, sign in again"
    is CloudException.InvalidCredentials -> "Wrong Steam username or password"
    is CloudException.GuardRequired -> "Steam Guard confirmation was cancelled or not completed"
    is CloudException.Network -> "Can't reach Steam. Check your connection and try again. (${e.msg})"
    is CloudException.Protocol -> "Unexpected response from Steam. Try again later. (${e.msg})"
}

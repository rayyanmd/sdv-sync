package dev.sdvsync.ui

import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import dev.sdvsync.auth.TokenSaveException
import dev.sdvsync.auth.TokenStore
import dev.sdvsync.auth.describeCloudError
import dev.sdvsync.auth.tokenSaveError
import dev.sdvsync.store.FolderStore
import dev.sdvsync.store.validateTree
import java.io.File
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.sdv_sync_core.Action
import uniffi.sdv_sync_core.CloudException
import uniffi.sdv_sync_core.FarmStatus
import uniffi.sdv_sync_core.InternalException
import uniffi.sdv_sync_core.Resolution
import uniffi.sdv_sync_core.SteamCloud
import uniffi.sdv_sync_core.StoreException
import uniffi.sdv_sync_core.SyncEngine
import uniffi.sdv_sync_core.SyncException
import uniffi.sdv_sync_core.SyncReport

data class UiState(
    val treeUri: Uri? = null,
    val farms: List<FarmStatus> = emptyList(),
    val busy: Boolean = false,
    val banner: String? = null,
    val confirmClose: Boolean = false,
)

/** The sync engine as the screen uses it; faked in JVM tests. */
interface Engine {
    suspend fun preview(): List<FarmStatus>
    suspend fun sync(res: Map<String, Resolution>): SyncReport
    fun close() {}
}

/** Opens a fresh Steam connection and engine for one preview or sync (a dropped connection is not re-established). */
fun interface EngineFactory {
    suspend fun open(tree: String): Engine
}

/** The picked Cinderbox saves tree, as a URI string. */
interface SavesFolder {
    /** The remembered tree, or null if none was picked (or its permission is gone). */
    fun saved(): String?
    fun isValid(tree: String): Boolean
    /** Keeps read+write access to [tree] across restarts and remembers it. */
    fun remember(tree: String)
    fun toUri(tree: String): Uri?
}

/**
 * Main screen: the picked saves folder, the farm preview, conflict choices and sync.
 * Engine calls run on [io]: the engine calls [FolderStore] synchronously from Rust.
 */
class MainViewModel(
    private val folder: SavesFolder,
    private val engines: EngineFactory,
    private val io: CoroutineDispatcher = Dispatchers.IO,
) : ViewModel() {
    private val _state = MutableStateFlow(UiState())
    val state: StateFlow<UiState> = _state.asStateFlow()

    /** The user's choice for each Conflict farm, passed to the next sync. */
    private val _resolutions = MutableStateFlow<Map<String, Resolution>>(emptyMap())
    val resolutions: StateFlow<Map<String, Resolution>> = _resolutions.asStateFlow()

    /** True when the Steam session no longer works; the activity goes back to Login. */
    private val _authExpired = MutableStateFlow(false)
    val authExpired: StateFlow<Boolean> = _authExpired.asStateFlow()

    private var tree: String? = null
    private var started = false

    /** Loads the remembered folder and previews it. Runs once per ViewModel (not again on rotation). */
    fun start() {
        if (started) return
        started = true
        tree = folder.saved()
        _state.update { it.copy(treeUri = tree?.let(folder::toUri)) }
        refresh()
    }

    /** After signing in again: clears the expired flag and reloads the preview. */
    fun onSignedIn() {
        started = true
        _authExpired.value = false
        if (tree == null) tree = folder.saved()
        _state.update { it.copy(treeUri = tree?.let(folder::toUri)) }
        refresh()
    }

    fun refresh() {
        val t = tree ?: return
        launchBusy {
            _state.update { it.copy(banner = null) }
            loadFarms(t)
        }
    }

    fun onTreePicked(picked: String) {
        if (_state.value.busy) return
        if (!folder.isValid(picked)) {
            _state.update { it.copy(banner = PICK_SAVES) }
            return
        }
        try {
            folder.remember(picked)
        } catch (e: SecurityException) {
            // The picker's grant can't be made persistent (revoked or not persistable).
            _state.update { it.copy(banner = FOLDER_ACCESS) }
            return
        }
        tree = picked
        _resolutions.value = emptyMap()
        _state.update { it.copy(treeUri = folder.toUri(picked), farms = emptyList(), banner = null) }
        refresh()
    }

    fun resolve(farmId: String, res: Resolution) {
        _resolutions.update { it + (farmId to res) }
    }

    /** Sync never starts directly: first ask the user to close Cinderbox. */
    fun onSyncClicked() {
        if (tree == null || _state.value.busy) return
        _state.update { it.copy(confirmClose = true) }
    }

    fun onSyncCancelled() {
        _state.update { it.copy(confirmClose = false) }
    }

    fun onSyncConfirmed() {
        _state.update { it.copy(confirmClose = false) }
        val t = tree ?: return
        val conflicts = _state.value.farms.filter { it.action == Action.CONFLICT }.map { it.farmId }.toSet()
        val res = _resolutions.value.filterKeys { it in conflicts }
        launchBusy {
            // Not cancellable: Steam commits file by file, so dropping the sync
            // (e.g. leaving the screen) could leave a half-updated cloud farm.
            val report = withEngine(t) { withContext(NonCancellable) { it.sync(res) } }
            _resolutions.value = emptyMap()
            val synced = syncedBanner(report)
            _state.update { it.copy(banner = synced) }
            // Show the new state; a failure here must not hide that the sync worked.
            try {
                loadFarms(t)
            } catch (e: Exception) {
                if (e is CancellationException || !isEngineError(e)) throw e
                if (!handleAuthExpired(e)) _state.update { it.copy(banner = "$synced. Couldn't refresh the list: ${errorBanner(e)}") }
            }
        }
    }

    private suspend fun loadFarms(t: String) {
        val farms = withEngine(t) { it.preview() }
        _state.update { it.copy(farms = farms) }
    }

    /** Opens a fresh engine for [t], runs [block] on [io], and closes the engine. */
    private suspend fun <T> withEngine(t: String, block: suspend (Engine) -> T): T = withContext(io) {
        val engine = engines.open(t)
        try {
            block(engine)
        } finally {
            engine.close()
        }
    }

    /** Runs [work] with [UiState.busy] set; engine errors become a banner (or go back to Login). Ignored while busy. */
    private fun launchBusy(work: suspend () -> Unit) {
        if (_state.value.busy) return
        _state.update { it.copy(busy = true) }
        viewModelScope.launch {
            try {
                work()
            } catch (e: Exception) {
                if (e is CancellationException || !isEngineError(e)) throw e
                if (!handleAuthExpired(e)) _state.update { it.copy(banner = errorBanner(e)) }
            } finally {
                _state.update { it.copy(busy = false) }
            }
        }
    }

    /** Handles an expired session; returns false if [e] is some other error. */
    private fun handleAuthExpired(e: Exception): Boolean {
        val cloud = (e as? SyncException.Cloud)?.e ?: e as? CloudException
        if (cloud !is CloudException.AuthExpired) return false
        _authExpired.value = true
        return true
    }

    companion object {
        const val PICK_SAVES = "Pick the StardewValley/desktop/Saves folder."
        const val FOLDER_ACCESS = "Couldn't keep access to that folder. Choose it again."

        fun syncedBanner(r: SyncReport): String {
            val base = "Synced: ${r.uploaded.size} uploaded, ${r.downloaded.size} downloaded"
            val k = r.skippedConflicts.size
            return if (k > 0) "$base, $k conflicts skipped" else base
        }

        private fun isEngineError(e: Exception) =
            e is CloudException || e is SyncException || e is InternalException || e is TokenSaveException

        fun errorBanner(e: Exception): String = when (e) {
            is CloudException -> describeCloudError(e)
            is TokenSaveException -> tokenSaveError(e)
            is InternalException -> "Internal error, please report it: ${e.message}"
            is SyncException.Cloud -> describeCloudError(e.e)
            is SyncException.GameRunning -> "Close Cinderbox first, then sync again."
            is SyncException.SaveTooNew ->
                "${e.farmId} was saved by game version ${e.save}, newer than ${e.game}. Not synced."
            is SyncException.Store -> "Can't read or write the saves folder: ${describe(e.e)}"
            is SyncException.Local -> "Sync failed: ${e.msg}"
            else -> "Sync failed: ${e.message}"
        }

        private fun describe(e: StoreException): String = when (e) {
            is StoreException.PermissionDenied -> "permission denied. Choose the folder again."
            is StoreException.NotFound -> "a file or folder is missing."
            is StoreException.Io -> e.msg
        }
    }
}

/** [SavesFolder] backed by SAF and SharedPreferences `settings`. */
class AndroidSavesFolder(ctx: Context) : SavesFolder {
    private val ctx = ctx.applicationContext
    private val prefs = ctx.getSharedPreferences("settings", Context.MODE_PRIVATE)

    override fun saved(): String? {
        val tree = prefs.getString(KEY_TREE, null) ?: return null
        val uri = Uri.parse(tree)
        val granted = ctx.contentResolver.persistedUriPermissions.any {
            it.uri == uri && it.isReadPermission && it.isWritePermission
        }
        return tree.takeIf { granted }
    }

    override fun isValid(tree: String) = validateTree(ctx, Uri.parse(tree))

    override fun remember(tree: String) {
        val uri = Uri.parse(tree)
        val flags = Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION
        ctx.contentResolver.takePersistableUriPermission(uri, flags)
        // Drop grants for any previously picked tree.
        for (p in ctx.contentResolver.persistedUriPermissions) {
            if (p.uri != uri) ctx.contentResolver.releasePersistableUriPermission(p.uri, flags)
        }
        prefs.edit().putString(KEY_TREE, tree).apply()
    }

    override fun toUri(tree: String): Uri = Uri.parse(tree)

    private companion object {
        const val KEY_TREE = "cinderbox_tree"
    }
}

/**
 * Real engines: signs in with the saved refresh token and builds a [SyncEngine] over
 * the picked folder. A missing token counts as an expired session.
 */
class SteamEngineFactory(ctx: Context, private val tokens: TokenStore) : EngineFactory {
    private val ctx = ctx.applicationContext

    override suspend fun open(tree: String): Engine {
        val (user, token) = tokens.load() ?: throw CloudException.AuthExpired()
        val cloud = SteamCloud.loginToken(user, token)
        try {
            tokens.save(user, cloud.refreshToken())
            val engine = SyncEngine(
                cloud,
                FolderStore(ctx, Uri.parse(tree)),
                File(ctx.filesDir, "manifest-cinderbox.json").path,
                File(ctx.filesDir, "backups/cinderbox").path,
                null,
            )
            return SteamEngine(cloud, engine)
        } catch (e: Throwable) {
            cloud.close()
            throw e
        }
    }

    private class SteamEngine(private val cloud: SteamCloud, private val engine: SyncEngine) : Engine {
        override suspend fun preview() = engine.preview()
        override suspend fun sync(res: Map<String, Resolution>) = engine.sync(res)
        override fun close() {
            engine.close()
            cloud.close()
        }
    }
}

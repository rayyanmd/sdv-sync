package dev.sdvsync

import android.net.Uri
import dev.sdvsync.auth.TokenSaveException
import dev.sdvsync.ui.Engine
import dev.sdvsync.ui.EngineFactory
import dev.sdvsync.ui.MainViewModel
import dev.sdvsync.ui.SavesFolder
import dev.sdvsync.ui.conflictText
import androidx.lifecycle.ViewModel
import androidx.lifecycle.ViewModelProvider
import androidx.lifecycle.ViewModelStore
import androidx.lifecycle.viewmodel.CreationExtras
import kotlin.reflect.KClass
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.setMain
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import uniffi.sdv_sync_core.Action
import uniffi.sdv_sync_core.CloudException
import uniffi.sdv_sync_core.FarmStatus
import uniffi.sdv_sync_core.Resolution
import uniffi.sdv_sync_core.SyncException
import uniffi.sdv_sync_core.SyncReport

@OptIn(ExperimentalCoroutinesApi::class)
class MainViewModelTest {
    private val dispatcher = UnconfinedTestDispatcher()

    /** Trees are plain strings here; `android.net.Uri` can't be built on the JVM. */
    private class FakeFolder(var saved: String? = null, val valid: Set<String> = setOf(SAVES)) : SavesFolder {
        val remembered = mutableListOf<String>()
        var rememberError: RuntimeException? = null
        override fun saved(): String? = saved
        override fun isValid(tree: String) = tree in valid
        override fun remember(tree: String) {
            rememberError?.let { throw it }
            remembered += tree
            saved = tree
        }
        override fun toUri(tree: String): Uri? = null
    }

    private class FakeEngine(
        var farms: List<FarmStatus> = emptyList(),
        var report: SyncReport = SyncReport(emptyList(), emptyList(), emptyList()),
        var previewError: Exception? = null,
        var syncError: Exception? = null,
        /** When set, sync suspends until it completes. */
        var syncGate: CompletableDeferred<Unit>? = null,
    ) : Engine {
        var previews = 0
        val syncs = mutableListOf<Map<String, Resolution>>()
        var syncsFinished = 0
        var closed = 0
        override fun close() {
            closed++
        }
        override suspend fun preview(): List<FarmStatus> {
            previews++
            previewError?.let { throw it }
            return farms
        }
        override suspend fun sync(res: Map<String, Resolution>): SyncReport {
            syncs += res
            syncGate?.await()
            syncError?.let { throw it }
            syncsFinished++
            return report
        }
    }

    private class FakeFactory(val engine: FakeEngine, var openError: Exception? = null) : EngineFactory {
        val opened = mutableListOf<String>()
        override suspend fun open(tree: String): Engine {
            opened += tree
            openError?.let { throw it }
            return engine
        }
    }

    @Before
    fun setUp() = Dispatchers.setMain(dispatcher)

    @After
    fun tearDown() = Dispatchers.resetMain()

    private fun vm(folder: FakeFolder, factory: FakeFactory) = MainViewModel(folder, factory, dispatcher)

    private fun farm(id: String, action: Action) = FarmStatus(id, null, action, null, null, null, null, null)

    @Test
    fun no_folder_shows_choose_button_state() {
        val factory = FakeFactory(FakeEngine())
        val vm = vm(FakeFolder(saved = null), factory)
        vm.start()

        val s = vm.state.value
        assertNull(s.treeUri)
        assertTrue(s.farms.isEmpty())
        assertFalse(s.busy)
        assertNull(s.banner)
        assertFalse(s.confirmClose)
        assertTrue("no Steam login without a folder", factory.opened.isEmpty())

        vm.onSyncClicked()
        assertFalse("no sync without a folder", vm.state.value.confirmClose)
    }

    @Test
    fun valid_tree_is_remembered_and_previewed() {
        val engine = FakeEngine(farms = listOf(farm("a_1", Action.DOWNLOAD)))
        val factory = FakeFactory(engine)
        val folder = FakeFolder()
        val vm = vm(folder, factory)
        vm.start()

        vm.onTreePicked(SAVES)

        assertEquals(listOf(SAVES), folder.remembered)
        assertEquals(listOf(SAVES), factory.opened)
        assertEquals(listOf(farm("a_1", Action.DOWNLOAD)), vm.state.value.farms)
        assertNull(vm.state.value.banner)
        assertFalse(vm.state.value.busy)
    }

    @Test
    fun invalid_tree_shows_pick_saves_banner() {
        val factory = FakeFactory(FakeEngine())
        val folder = FakeFolder()
        val vm = vm(folder, factory)
        vm.start()

        vm.onTreePicked("content://tree/primary%3AStardewValley%2Fdesktop")

        assertEquals("Pick the StardewValley/desktop/Saves folder.", vm.state.value.banner)
        assertTrue(folder.remembered.isEmpty())
        assertNull(folder.saved)
        assertTrue(factory.opened.isEmpty())
    }

    @Test
    fun sync_asks_to_close_cinderbox_first() {
        val engine = FakeEngine(farms = listOf(farm("a_1", Action.UPLOAD)))
        val vm = vm(FakeFolder(saved = SAVES), FakeFactory(engine))
        vm.start()

        vm.onSyncClicked()

        assertTrue(vm.state.value.confirmClose)
        assertTrue(engine.syncs.isEmpty())

        vm.onSyncCancelled()
        assertFalse(vm.state.value.confirmClose)
        assertTrue(engine.syncs.isEmpty())
    }

    @Test
    fun conflict_resolution_passed_to_sync() {
        val engine = FakeEngine(
            farms = listOf(farm("a_1", Action.CONFLICT), farm("b_2", Action.CONFLICT), farm("c_3", Action.UPLOAD)),
            report = SyncReport(uploaded = listOf("a_1", "c_3"), downloaded = emptyList(), skippedConflicts = listOf("b_2")),
        )
        val vm = vm(FakeFolder(saved = SAVES), FakeFactory(engine))
        vm.start()

        vm.resolve("a_1", Resolution.KEEP_PHONE)
        assertEquals(mapOf("a_1" to Resolution.KEEP_PHONE), vm.resolutions.value)
        vm.onSyncClicked()
        vm.onSyncConfirmed()

        assertEquals(listOf(mapOf("a_1" to Resolution.KEEP_PHONE)), engine.syncs)
        assertFalse(vm.state.value.confirmClose)
        assertFalse(vm.state.value.busy)
        assertEquals("Synced: 2 uploaded, 0 downloaded, 1 conflicts skipped", vm.state.value.banner)
        assertTrue("resolutions are used once", vm.resolutions.value.isEmpty())
    }

    @Test
    fun sync_success_banner_without_conflicts() {
        val engine = FakeEngine(
            farms = listOf(farm("a_1", Action.DOWNLOAD)),
            report = SyncReport(uploaded = emptyList(), downloaded = listOf("a_1"), skippedConflicts = emptyList()),
        )
        val vm = vm(FakeFolder(saved = SAVES), FakeFactory(engine))
        vm.start()

        vm.onSyncClicked()
        vm.onSyncConfirmed()

        assertEquals("Synced: 0 uploaded, 1 downloaded", vm.state.value.banner)
        assertEquals(emptyMap<String, Resolution>(), engine.syncs.single())
    }

    @Test
    fun auth_expired_navigates_to_login() {
        val engine = FakeEngine(farms = listOf(farm("a_1", Action.UPLOAD)))
        val vm = vm(FakeFolder(saved = SAVES), FakeFactory(engine))
        vm.start()
        assertFalse(vm.authExpired.value)

        engine.syncError = SyncException.Cloud(CloudException.AuthExpired())
        vm.onSyncClicked()
        vm.onSyncConfirmed()

        assertTrue(vm.authExpired.value)
        assertNull("login screen shows the message, not a banner", vm.state.value.banner)
        assertFalse(vm.state.value.busy)

        // Signing in again clears the flag and reloads the farms.
        engine.syncError = null
        val before = engine.previews
        vm.onSignedIn()
        assertFalse(vm.authExpired.value)
        assertEquals(before + 1, engine.previews)
    }

    @Test
    fun expired_token_at_login_navigates_to_login() {
        val factory = FakeFactory(FakeEngine(), openError = CloudException.AuthExpired())
        val vm = vm(FakeFolder(saved = SAVES), factory)

        vm.start()

        assertTrue(vm.authExpired.value)
    }

    @Test
    fun engine_errors_show_banner_instead_of_crashing() {
        val engine = FakeEngine(previewError = CloudException.Network("timed out"))
        val vm = vm(FakeFolder(saved = SAVES), FakeFactory(engine))

        vm.start()

        assertTrue(vm.state.value.banner!!.startsWith("Can't reach Steam"))
        assertFalse(vm.state.value.busy)
        assertFalse(vm.authExpired.value)

        engine.previewError = null
        engine.syncError = uniffi.sdv_sync_core.InternalException("boom")
        vm.onSyncClicked()
        vm.onSyncConfirmed()
        assertTrue(vm.state.value.banner!!.contains("boom"))
        assertFalse(vm.state.value.busy)
    }

    @Test
    fun conflict_text_shows_both_dates_and_neutral_wording() {
        val f = FarmStatus("a_1", "Ann", Action.CONFLICT, "1.6.14", "1.6.15", "Spring 12, Year 3", "Fall 5, Year 4", 1_700_000_000L)
        val text = conflictText(f) { "T$it" }
        assertEquals(
            "The phone and Steam Cloud copies differ.\n\n" +
                "Phone: Spring 12, Year 3\n" +
                "Steam Cloud: Fall 5, Year 4 (uploaded T1700000000)\n\n" +
                "Which copy should win?",
            text,
        )
        assertFalse(text.contains("since the last sync"))

        val bare = conflictText(farm("b_2", Action.CONFLICT)) { "T$it" }
        assertEquals(
            "The phone and Steam Cloud copies differ.\n\nPhone: date unknown\nSteam Cloud: date unknown\n\nWhich copy should win?",
            bare,
        )
    }

    @Test
    fun leaving_the_screen_mid_sync_lets_the_sync_finish() {
        val gate = CompletableDeferred<Unit>()
        val engine = FakeEngine(farms = listOf(farm("a_1", Action.UPLOAD)), syncGate = gate)
        val store = ViewModelStore()
        val vm = ViewModelProvider.create(
            store,
            object : ViewModelProvider.Factory {
                @Suppress("UNCHECKED_CAST")
                override fun <T : ViewModel> create(modelClass: KClass<T>, extras: CreationExtras): T =
                    vm(FakeFolder(saved = SAVES), FakeFactory(engine)) as T
            },
        )[MainViewModel::class]
        vm.start()
        vm.onSyncClicked()
        vm.onSyncConfirmed()
        assertEquals(1, engine.syncs.size)
        assertEquals(0, engine.syncsFinished)

        store.clear() // cancels viewModelScope, as leaving the screen does
        gate.complete(Unit)

        assertEquals("a cancelled scope must not abandon a sync half way", 1, engine.syncsFinished)
        assertTrue("engine closed after the sync", engine.closed >= 2)
    }

    @Test
    fun lost_folder_permission_on_pick_shows_banner() {
        val factory = FakeFactory(FakeEngine())
        val folder = FakeFolder().apply { rememberError = SecurityException("no persistable grant") }
        val vm = vm(folder, factory)
        vm.start()

        vm.onTreePicked(SAVES)

        assertEquals(MainViewModel.FOLDER_ACCESS, vm.state.value.banner)
        assertNull(vm.state.value.treeUri)
        assertTrue(factory.opened.isEmpty())
        assertFalse(vm.state.value.busy)
    }

    @Test
    fun token_save_failure_shows_banner_instead_of_crashing() {
        val err = TokenSaveException(java.security.ProviderException("keystore daemon died"))
        val vm = vm(FakeFolder(saved = SAVES), FakeFactory(FakeEngine(), openError = err))

        vm.start()

        assertTrue(vm.state.value.banner!!.startsWith("Couldn't store the Steam session"))
        assertFalse(vm.state.value.busy)
        assertFalse(vm.authExpired.value)
    }

    private companion object {
        const val SAVES = "content://tree/primary%3AStardewValley%2Fdesktop%2FSaves"
    }
}

package dev.sdvsync.store

import android.content.Context
import android.net.Uri
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import uniffi.sdv_sync_core.FileBlob
import uniffi.sdv_sync_core.StoreException

/**
 * Runs FolderStore against a file-backed DocumentFile tree under the app's own
 * external files dir. Never touches Cinderbox's folder.
 */
@RunWith(AndroidJUnit4::class)
class FolderStoreTest {
    private lateinit var ctx: Context
    private lateinit var base: File
    private lateinit var saves: File

    @Before
    fun setUp() {
        ctx = InstrumentationRegistry.getInstrumentation().targetContext
        base = File(ctx.getExternalFilesDir(null), "folderstore-test-${System.nanoTime()}")
        saves = File(base, "Saves")
        assertTrue(saves.mkdirs())
    }

    @After
    fun tearDown() {
        base.deleteRecursively()
    }

    private fun store(failOnWrite: Int? = null) = FolderStore(ctx, Uri.fromFile(saves), failOnWrite)

    private fun blob(rel: String, text: String) = FileBlob(rel, text.toByteArray(), 0L)

    private fun put(rel: String, text: String) {
        val f = File(saves, rel)
        f.parentFile!!.mkdirs()
        f.writeText(text)
    }

    private fun leftovers(): List<String> =
        saves.list()!!.filter { it.startsWith(".sdvsync-") }

    @Test
    fun writeFarmAtomic_then_list_and_read_roundtrip() {
        val s = store()
        s.writeFarmAtomic("Bob_1", listOf(blob("Bob_1/Bob_1", "farm v1"), blob("Bob_1/SaveGameInfo", "info v1")))
        assertEquals(listOf("Bob_1/Bob_1", "Bob_1/SaveGameInfo"), s.listFiles().sorted())
        assertArrayEquals("farm v1".toByteArray(), s.read("Bob_1/Bob_1"))
        assertArrayEquals("info v1".toByteArray(), s.read("Bob_1/SaveGameInfo"))

        // A rewrite replaces the direct files exactly (stale files go away).
        s.writeFarmAtomic("Bob_1", listOf(blob("Bob_1/Bob_1", "farm v2")))
        assertEquals(listOf("Bob_1/Bob_1"), s.listFiles())
        assertArrayEquals("farm v2".toByteArray(), s.read("Bob_1/Bob_1"))
        assertEquals(emptyList<String>(), leftovers())
    }

    @Test
    fun writeFarmAtomic_failure_keeps_old_files() {
        put("Bob_1/Bob_1", "old farm")
        put("Bob_1/SaveGameInfo", "old info")
        put("Bob_1/Bob_1_old", "old backup")
        try {
            store(failOnWrite = 1).writeFarmAtomic(
                "Bob_1",
                listOf(blob("Bob_1/Bob_1", "new farm"), blob("Bob_1/SaveGameInfo", "new info"), blob("Bob_1/Bob_1_old", "x")),
            )
            fail("expected StoreException")
        } catch (e: StoreException) {
            // expected
        }
        assertEquals("old farm", File(saves, "Bob_1/Bob_1").readText())
        assertEquals("old info", File(saves, "Bob_1/SaveGameInfo").readText())
        assertEquals("old backup", File(saves, "Bob_1/Bob_1_old").readText())
        assertEquals(listOf("Bob_1"), saves.list()!!.toList())
        assertEquals(emptyList<String>(), leftovers())
    }

    @Test
    fun writeFarmAtomic_error_is_reported_as_Io_and_keeps_old_files() {
        // A JVM Error (OOM, StackOverflow) must reach Rust as a failure, never as success.
        put("Bob_1/Bob_1", "old farm")
        put("Bob_1/SaveGameInfo", "old info")
        for (err in listOf<Throwable>(OutOfMemoryError("injected"), StackOverflowError("injected"))) {
            val s = FolderStore(ctx, Uri.fromFile(saves), failOnWrite = 1) { err }
            try {
                s.writeFarmAtomic("Bob_1", listOf(blob("Bob_1/Bob_1", "new farm"), blob("Bob_1/SaveGameInfo", "new info")))
                fail("expected StoreException.Io for $err")
            } catch (e: StoreException.Io) {
                assertTrue(e.msg, e.msg.contains(err.javaClass.simpleName))
            }
            assertEquals("old farm", File(saves, "Bob_1/Bob_1").readText())
            assertEquals("old info", File(saves, "Bob_1/SaveGameInfo").readText())
            assertEquals(listOf("Bob_1"), saves.list()!!.toList())
            assertEquals(emptyList<String>(), leftovers())
        }
    }

    @Test
    fun writeFarmAtomic_keeps_nested_subdirs() {
        put("Bob_1/Bob_1", "old farm")
        put("Bob_1/mods/data.json", "mod data")
        put("Bob_1/mods/deeper/x.bin", "deep")
        store().writeFarmAtomic("Bob_1", listOf(blob("Bob_1/Bob_1", "new farm")))
        assertEquals("new farm", File(saves, "Bob_1/Bob_1").readText())
        assertEquals("mod data", File(saves, "Bob_1/mods/data.json").readText())
        assertEquals("deep", File(saves, "Bob_1/mods/deeper/x.bin").readText())
        assertEquals(emptyList<String>(), leftovers())
    }

    @Test
    fun writeFarmAtomic_new_farm() {
        put("Other_2/Other_2", "other")
        store().writeFarmAtomic("New_3", listOf(blob("New_3/New_3", "n"), blob("New_3/SaveGameInfo", "i")))
        assertEquals(
            listOf("New_3/New_3", "New_3/SaveGameInfo", "Other_2/Other_2"),
            store().listFiles().sorted(),
        )
        assertEquals(emptyList<String>(), leftovers())
    }

    @Test
    fun writeFarmAtomic_rejects_blob_outside_farm() {
        put("Bob_1/Bob_1", "old farm")
        for (bad in listOf("Other_2/Bob_1", "Bob_1/sub/x", "Bob_1/", "Bob_1/.hidden")) {
            try {
                store().writeFarmAtomic("Bob_1", listOf(blob(bad, "x")))
                fail("expected StoreException for $bad")
            } catch (e: StoreException.Io) {
                // expected
            }
        }
        assertEquals("old farm", File(saves, "Bob_1/Bob_1").readText())
        assertEquals(emptyList<String>(), leftovers())
    }

    @Test
    fun writeFarmAtomic_recovers_interrupted_swap() {
        // A crash between "farm -> old" and "tmp -> farm" leaves only old + tmp.
        put(".sdvsync-old-Bob_1/Bob_1", "pre-crash farm")
        put(".sdvsync-tmp-Bob_1/Bob_1", "half written")
        try {
            store().writeFarmAtomic("Bob_1", listOf(blob("Bob_1/Bob_1", "new")))
            fail("expected StoreException")
        } catch (e: StoreException.Io) {
            // The old farm is restored and the caller must rescan (and back it up).
        }
        assertEquals("pre-crash farm", File(saves, "Bob_1/Bob_1").readText())
        assertEquals(emptyList<String>(), leftovers())

        // A crash after "tmp -> farm" leaves a stale old copy beside the new farm.
        put(".sdvsync-old-Bob_1/Bob_1", "stale")
        store().writeFarmAtomic("Bob_1", listOf(blob("Bob_1/Bob_1", "newer")))
        assertEquals("newer", File(saves, "Bob_1/Bob_1").readText())
        assertEquals(emptyList<String>(), leftovers())
    }

    @Test
    fun list_skips_dot_dirs() {
        put("Bob_1/Bob_1", "a")
        put("Bob_1/.nomedia", "dot file")
        put("Bob_1/sub/nested", "nested")
        put(".sdvsync-tmp-X/X", "tmp")
        put(".hidden/file", "h")
        put("stray_root_file", "r")
        assertEquals(listOf("Bob_1/Bob_1"), store().listFiles())
    }

    @Test
    fun list_throws_when_tree_missing() {
        base.deleteRecursively()
        try {
            store().listFiles()
            fail("expected StoreException")
        } catch (e: StoreException) {
            // expected: never an empty (partial) list
        }
    }

    @Test
    fun read_missing_file_is_NotFound() {
        put("Bob_1/Bob_1", "a")
        try {
            store().read("Bob_1/nope")
            fail("expected NotFound")
        } catch (e: StoreException.NotFound) {
            // expected
        }
        try {
            store().read("Nope_9/Nope_9")
            fail("expected NotFound")
        } catch (e: StoreException.NotFound) {
            // expected
        }
    }

    @Test
    fun isGameRunning_is_null() {
        assertNull(store().isGameRunning())
    }

    @Test
    fun rejects_tree_not_named_Saves() {
        val desktop = File(base, "desktop").apply { mkdirs() }
        assertFalse(validateTree(ctx, Uri.fromFile(desktop)))
        assertFalse(validateTree(ctx, Uri.fromFile(base)))
        assertTrue(validateTree(ctx, Uri.fromFile(saves)))
    }
}

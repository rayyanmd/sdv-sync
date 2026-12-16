package dev.sdvsync.engine

import android.content.Context
import android.net.Uri
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import dev.sdvsync.store.FolderStore
import java.io.File
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import uniffi.sdv_sync_core.Action
import uniffi.sdv_sync_core.FakeSteamCloud
import uniffi.sdv_sync_core.SyncEngine

/**
 * The real Rust engine (through the UniFFI bindings) over the real [FolderStore],
 * with an in-memory Steam Cloud (feature `fake`, debug builds only). Uses a
 * file-backed DocumentFile tree under the app's own external files dir; never
 * touches Cinderbox's folder or Steam.
 */
@RunWith(AndroidJUnit4::class)
class EngineFolderStoreTest {
    private lateinit var ctx: Context
    private lateinit var base: File
    private lateinit var saves: File

    @Before
    fun setUp() {
        ctx = InstrumentationRegistry.getInstrumentation().targetContext
        base = File(ctx.getExternalFilesDir(null), "engine-test-${System.nanoTime()}")
        saves = File(base, "Saves")
        assertTrue(saves.mkdirs())
    }

    @After
    fun tearDown() {
        base.deleteRecursively()
    }

    private fun engine(cloud: FakeSteamCloud) = SyncEngine.withFakeCloud(
        cloud,
        FolderStore(ctx, Uri.fromFile(saves)),
        File(base, "manifest.json").path,
        File(base, "backups").path,
    )

    private fun <T> io(block: suspend () -> T): T = runBlocking(Dispatchers.IO) { block() }

    @Test
    fun download_then_upload_through_folder_store() {
        val info = "﻿<?xml version=\"1.0\"?><Farmer><name>Bob</name><gameVersion>1.6.15</gameVersion></Farmer>".toByteArray()
        val farm = ByteArray(70_000) { (it * 31 + 7).toByte() } // binary, not valid UTF-8
        val cloud = FakeSteamCloud()
        cloud.put("Bob_1/SaveGameInfo", info)
        cloud.put("Bob_1/Bob_1", farm)

        engine(cloud).use { e ->
            val before = io { e.preview() }
            assertEquals(listOf("Bob_1" to Action.DOWNLOAD), before.map { it.farmId to it.action })
            assertEquals("Bob", before.single().farmName)

            val r = io { e.sync(emptyMap()) }
            assertEquals(listOf("Bob_1"), r.downloaded)
        }
        assertArrayEquals(info, File(saves, "Bob_1/SaveGameInfo").readBytes())
        assertArrayEquals(farm, File(saves, "Bob_1/Bob_1").readBytes())
        assertEquals(setOf("Bob_1"), saves.list()!!.toSet())

        engine(cloud).use { e ->
            assertEquals(Action.IN_SYNC, io { e.preview() }.single().action)

            // Play on the phone: the farm file changes.
            val played = farm.copyOf().also { it[0] = (it[0] + 1).toByte() } + byteArrayOf(1, 2, 3)
            File(saves, "Bob_1/Bob_1").writeBytes(played)
            assertEquals(Action.UPLOAD, io { e.preview() }.single().action)

            val r = io { e.sync(emptyMap()) }
            assertEquals(listOf("Bob_1"), r.uploaded)
            assertArrayEquals(played, cloud.get("Bob_1/Bob_1"))
            assertArrayEquals(info, cloud.get("Bob_1/SaveGameInfo"))
            assertEquals(Action.IN_SYNC, io { e.preview() }.single().action)
        }
    }
}

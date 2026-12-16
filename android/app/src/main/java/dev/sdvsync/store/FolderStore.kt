package dev.sdvsync.store

import android.content.Context
import android.net.Uri
import android.provider.DocumentsContract
import android.util.Log
import androidx.documentfile.provider.DocumentFile
import java.io.File
import java.io.FileNotFoundException
import java.io.IOException
import uniffi.sdv_sync_core.FileBlob
import uniffi.sdv_sync_core.LocalStore
import uniffi.sdv_sync_core.StoreException

/**
 * Cinderbox's saves folder (one subfolder per farm) through a SAF tree the user
 * picked once. Every failure, including a JVM `Error`, leaves as a [StoreException].
 *
 * @param failOnWrite test-only: the 0-based index of the blob whose write fails
 *   inside [writeFarmAtomic].
 * @param writeFailure test-only: what that failing write throws.
 */
class FolderStore(
    ctx: Context,
    private val tree: Uri,
    private val failOnWrite: Int? = null,
    private val writeFailure: () -> Throwable = { IOException("injected write failure") },
) : LocalStore {
    private val ctx = ctx.applicationContext

    override fun listFiles(): List<String> = guard {
        val out = mutableListOf<String>()
        for (farm in children(root())) {
            val farmName = nameOf(farm)
            if (farmName.startsWith(".") || !farm.isDirectory) continue
            for (f in children(farm)) {
                val name = nameOf(f)
                if (!name.startsWith(".") && f.isFile) out += "$farmName/$name"
            }
        }
        out
    }

    override fun read(relPath: String): ByteArray = guard {
        val (farmId, name) = splitRel(relPath)
        val farm = childNamed(root(), farmId)?.takeIf { it.isDirectory } ?: throw StoreException.NotFound()
        val file = childNamed(farm, name)?.takeIf { it.isFile } ?: throw StoreException.NotFound()
        ctx.contentResolver.openInputStream(file.uri)?.use { it.readBytes() }
            ?: throw StoreException.Io("can't open $relPath")
    }

    /**
     * Writes `.sdvsync-tmp-<farm>`, renames the farm to `.sdvsync-old-<farm>`,
     * renames tmp to the farm, then deletes old. Nested subdirectories of the old
     * farm are copied into tmp first, so they survive. On failure tmp is deleted
     * and old is renamed back.
     */
    override fun writeFarmAtomic(farmId: String, files: List<FileBlob>) = guard {
        checkName(farmId, "farm id")
        val names = files.map { blob ->
            val (farm, name) = splitRel(blob.relPath)
            if (farm != farmId) throw StoreException.Io("${blob.relPath} is not in farm $farmId")
            name
        }
        if (names.toSet().size != names.size) throw StoreException.Io("duplicate file in farm $farmId")

        val tmpName = ".sdvsync-tmp-$farmId"
        val oldName = ".sdvsync-old-$farmId"
        val root = root()
        var entries = children(root).associateBy { nameOf(it) }

        // Leftovers of an interrupted write.
        entries[tmpName]?.let { deleteOrThrow(it) }
        entries[oldName]?.let { old ->
            if (entries[farmId] == null) {
                // Interrupted between "farm -> old" and "tmp -> farm": put the farm
                // back and make the caller rescan (and back it up) before overwriting.
                renameExact(old, farmId)
                throw StoreException.Io("restored $farmId from an interrupted write; sync again")
            }
            // Interrupted after "tmp -> farm": old is a stale pre-image.
            deleteOrThrow(old)
        }
        entries = children(root).associateBy { nameOf(it) }
        val farm = entries[farmId]
        if (farm != null && !farm.isDirectory) throw StoreException.Io("$farmId is not a folder")

        val tmp = root.createDirectory(tmpName) ?: throw StoreException.Io("can't create $tmpName")
        var moved: DocumentFile? = null
        try {
            if (nameOf(tmp) != tmpName) throw StoreException.Io("can't create $tmpName")
            files.forEachIndexed { i, blob ->
                if (i == failOnWrite) throw writeFailure()
                writeFile(tmp, names[i], blob.bytes)
            }
            if (farm != null) {
                for (child in children(farm)) if (child.isDirectory) copyTree(child, tmp)
                renameExact(farm, oldName)
                moved = farm
            }
            renameExact(tmp, farmId)
        } catch (e: Throwable) {
            // Throwable, not Exception: an Error mid-write must still clean up.
            quietly { tmp.delete() }
            moved?.let { old -> quietly { renameExact(old, farmId) } }
            throw e
        }
        moved?.let { if (!it.delete()) Log.w(TAG, "couldn't delete $oldName; next write removes it") }
        Unit
    }

    /** Folder mode can't see whether Cinderbox is running. */
    override fun isGameRunning(): Boolean? = null

    private fun root(): DocumentFile = treeRoot(ctx, tree) ?: throw StoreException.NotFound()

    /**
     * Children of [dir], or an exception: `DocumentFile.listFiles()` returns an
     * empty array when the listing fails, so the count is checked independently.
     */
    private fun children(dir: DocumentFile): List<DocumentFile> {
        val uri = dir.uri
        val expected = if (uri.scheme == "file") {
            val f = File(uri.path!!)
            f.list()?.size ?: when {
                !f.exists() -> throw StoreException.NotFound()
                !f.canRead() -> throw StoreException.PermissionDenied()
                else -> throw StoreException.Io("can't list ${f.name}")
            }
        } else {
            val kids = DocumentsContract.buildChildDocumentsUriUsingTree(uri, DocumentsContract.getDocumentId(uri))
            ctx.contentResolver.query(kids, arrayOf(DocumentsContract.Document.COLUMN_DOCUMENT_ID), null, null, null)
                ?.use { it.count } ?: throw StoreException.Io("can't list ${dir.name}")
        }
        val list = dir.listFiles()
        if (list.size != expected) throw StoreException.Io("incomplete listing of ${dir.name}")
        return list.toList()
    }

    private fun childNamed(dir: DocumentFile, name: String): DocumentFile? =
        children(dir).firstOrNull { nameOf(it) == name }

    private fun nameOf(doc: DocumentFile): String = doc.name ?: throw StoreException.Io("unreadable entry ${doc.uri}")

    private fun writeFile(dir: DocumentFile, name: String, bytes: ByteArray) {
        val f = dir.createFile(MIME, name) ?: throw StoreException.Io("can't create $name")
        if (nameOf(f) != name) renameExact(f, name)
        val out = ctx.contentResolver.openOutputStream(f.uri, "w") ?: throw StoreException.Io("can't write $name")
        out.use { it.write(bytes) }
    }

    private fun copyTree(src: DocumentFile, destParent: DocumentFile) {
        val name = nameOf(src)
        if (src.isDirectory) {
            val d = destParent.createDirectory(name) ?: throw StoreException.Io("can't create $name")
            if (nameOf(d) != name) throw StoreException.Io("can't create $name")
            for (child in children(src)) copyTree(child, d)
        } else {
            val bytes = ctx.contentResolver.openInputStream(src.uri)?.use { it.readBytes() }
                ?: throw StoreException.Io("can't read $name")
            writeFile(destParent, name, bytes)
        }
    }

    /** Rename and check the result: SAF renames to a unique name rather than failing on a clash. */
    private fun renameExact(doc: DocumentFile, name: String) {
        val before = nameOf(doc)
        if (!doc.renameTo(name)) throw StoreException.Io("can't rename $before to $name")
        if (nameOf(doc) != name) {
            quietly { doc.renameTo(before) }
            throw StoreException.Io("can't rename $before to $name")
        }
    }

    private fun deleteOrThrow(doc: DocumentFile) {
        if (!doc.delete()) throw StoreException.Io("can't delete ${doc.name}")
    }

    private fun splitRel(relPath: String): Pair<String, String> {
        val parts = relPath.split('/')
        if (parts.size != 2) throw StoreException.Io("bad path $relPath")
        checkName(parts[0], "farm in $relPath")
        checkName(parts[1], "file in $relPath")
        return parts[0] to parts[1]
    }

    private fun checkName(name: String, what: String) {
        if (name.isEmpty() || name.startsWith(".") || name.contains('/')) throw StoreException.Io("bad $what: '$name'")
    }

    /** Best-effort cleanup that must not mask the original failure. */
    private inline fun quietly(block: () -> Unit) {
        try {
            block()
        } catch (e: Exception) {
            Log.w(TAG, "cleanup failed", e)
        }
    }

    private inline fun <T> guard(block: () -> T): T =
        try {
            block()
        } catch (e: StoreException) {
            throw e
        } catch (e: SecurityException) {
            throw StoreException.PermissionDenied()
        } catch (e: FileNotFoundException) {
            throw StoreException.NotFound()
        } catch (e: Exception) {
            throw StoreException.Io(e.message ?: e.toString())
        } catch (e: Throwable) {
            // UniFFI's callback glue only catches Exception: an Error escaping here
            // would reach Rust as success.
            throw StoreException.Io(e.toString())
        }

    private companion object {
        const val TAG = "FolderStore"
        const val MIME = "application/octet-stream"
    }
}

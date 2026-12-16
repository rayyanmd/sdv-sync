package dev.sdvsync.store

import android.content.Context
import android.net.Uri
import android.provider.DocumentsContract
import androidx.documentfile.provider.DocumentFile
import java.io.File

object Cinderbox {
    const val PACKAGE = "com.game.cinderbox"
    const val SAVES_REL = "StardewValley/desktop/Saves"

    /** Where the folder picker opens (`EXTRA_INITIAL_URI`). */
    fun initialTreeUri(): Uri =
        DocumentsContract.buildDocumentUri("com.android.externalstorage.documents", "primary:$SAVES_REL")
}

/**
 * True only if the picked tree is named `Saves`. Picking `StardewValley/` or
 * `desktop/` would make `cinderbox-internal/` and `smapi-internal/` look like farms.
 */
fun validateTree(ctx: Context, tree: Uri): Boolean =
    try {
        treeRoot(ctx, tree)?.name == "Saves"
    } catch (e: Exception) {
        false
    }

/**
 * The DocumentFile for a picked tree. `file://` URIs (tests) map to a file-backed
 * DocumentFile; everything else is a SAF tree URI.
 */
internal fun treeRoot(ctx: Context, tree: Uri): DocumentFile? =
    if (tree.scheme == "file") DocumentFile.fromFile(File(tree.path!!)) else DocumentFile.fromTreeUri(ctx, tree)

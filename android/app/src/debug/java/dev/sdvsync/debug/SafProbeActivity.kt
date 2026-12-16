package dev.sdvsync.debug

import android.app.Activity
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.provider.DocumentsContract
import android.util.Log
import android.widget.Button
import android.widget.LinearLayout
import android.widget.TextView
import androidx.activity.ComponentActivity
import androidx.activity.result.contract.ActivityResultContracts
import androidx.documentfile.provider.DocumentFile
import dev.sdvsync.store.Cinderbox
import dev.sdvsync.store.validateTree

/**
 * Throwaway probe (Task 7 Step 1): can we pick Cinderbox's saves folder via SAF,
 * list it, and create/delete a file in it? Launch with
 * `adb shell am start -n dev.sdvsync/.debug.SafProbeActivity`; read `adb logcat -s SafProbe`.
 */
class SafProbeActivity : ComponentActivity() {
    private lateinit var status: TextView

    private val pick = registerForActivityResult(ActivityResultContracts.StartActivityForResult()) { res ->
        val tree = res.data?.data
        if (res.resultCode != Activity.RESULT_OK || tree == null) {
            log("picker cancelled (result ${res.resultCode})")
        } else {
            Thread { probe(tree) }.start()
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        status = TextView(this)
        val button = Button(this).apply {
            text = "Pick Cinderbox Saves folder"
            setOnClickListener {
                pick.launch(
                    Intent(Intent.ACTION_OPEN_DOCUMENT_TREE).apply {
                        putExtra(DocumentsContract.EXTRA_INITIAL_URI, Cinderbox.initialTreeUri())
                        addFlags(
                            Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION or
                                Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION,
                        )
                    },
                )
            }
        }
        setContentView(
            LinearLayout(this).apply {
                orientation = LinearLayout.VERTICAL
                setPadding(48, 96, 48, 48)
                addView(button)
                addView(status)
            },
        )
    }

    private fun probe(tree: Uri) {
        try {
            contentResolver.takePersistableUriPermission(
                tree,
                Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION,
            )
            log("tree uri: $tree (persistable read+write taken)")
            val root = DocumentFile.fromTreeUri(this, tree)!!
            log("display name: ${root.name}")
            log("children: ${root.listFiles().map { it.name }}")
            log("validateTree: ${validateTree(this, tree)}")
            val probe = root.createFile("application/octet-stream", "sdvsync-probe")
            if (probe == null) {
                log("create sdvsync-probe: FAILED")
                return
            }
            log("create sdvsync-probe: OK (name ${probe.name})")
            log("delete sdvsync-probe: ${if (probe.delete()) "OK" else "FAILED"}")
        } catch (e: Exception) {
            Log.e(TAG, "probe failed", e)
            log("probe failed: $e")
        }
    }

    private fun log(msg: String) {
        Log.i(TAG, msg)
        runOnUiThread { status.append("$msg\n") }
    }

    private companion object {
        const val TAG = "SafProbe"
    }
}

package dev.sdvsync.ui

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SuggestionChip
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import dev.sdvsync.store.Cinderbox
import uniffi.sdv_sync_core.Action
import uniffi.sdv_sync_core.FarmStatus
import uniffi.sdv_sync_core.Resolution

@Composable
fun MainScreen(vm: MainViewModel) {
    val state by vm.state.collectAsState()
    val resolutions by vm.resolutions.collectAsState()
    LaunchedEffect(Unit) { vm.start() }

    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { uri ->
        uri?.let { vm.onTreePicked(it.toString()) }
    }
    val pickFolder = { picker.launch(Cinderbox.initialTreeUri()) }
    var conflictFor by rememberSaveable { mutableStateOf<String?>(null) }

    Column(
        modifier = Modifier.fillMaxSize().padding(16.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Text("Stardew Valley saves", style = MaterialTheme.typography.headlineSmall)
        if (state.busy) LinearProgressIndicator(Modifier.fillMaxWidth())
        state.banner?.let { banner ->
            Card(Modifier.fillMaxWidth()) { Text(banner, Modifier.padding(12.dp)) }
        }

        if (state.treeUri == null) {
            Box(Modifier.fillMaxWidth().weight(1f), contentAlignment = Alignment.Center) {
                Button(enabled = !state.busy, onClick = pickFolder) { Text("Choose Cinderbox saves folder") }
            }
        } else {
            LazyColumn(Modifier.fillMaxWidth().weight(1f)) {
                items(state.farms, key = { it.farmId }) { farm ->
                    FarmRow(farm, resolutions[farm.farmId]) { conflictFor = farm.farmId }
                    HorizontalDivider()
                }
            }
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                TextButton(enabled = !state.busy, onClick = pickFolder) { Text("Change folder") }
                TextButton(enabled = !state.busy, onClick = vm::refresh) { Text("Refresh") }
                Box(Modifier.weight(1f), contentAlignment = Alignment.CenterEnd) {
                    Button(enabled = !state.busy, onClick = vm::onSyncClicked) { Text("Sync") }
                }
            }
        }
    }

    if (state.confirmClose) {
        AlertDialog(
            onDismissRequest = vm::onSyncCancelled,
            text = { Text("Close Cinderbox before syncing. Is it closed?") },
            confirmButton = { TextButton(onClick = vm::onSyncConfirmed) { Text("Sync") } },
            dismissButton = { TextButton(onClick = vm::onSyncCancelled) { Text("Cancel") } },
        )
    }

    conflictFor?.let { farmId ->
        val farm = state.farms.find { it.farmId == farmId }
        val name = farm?.let(::displayName) ?: farmId
        val choose = { res: Resolution ->
            vm.resolve(farmId, res)
            conflictFor = null
        }
        AlertDialog(
            onDismissRequest = { conflictFor = null },
            title = { Text(name) },
            text = { Text(farm?.let(::conflictText) ?: "The phone and Steam Cloud copies differ. Which copy should win?") },
            confirmButton = { TextButton(onClick = { choose(Resolution.KEEP_CLOUD) }) { Text("Keep Steam Cloud") } },
            dismissButton = { TextButton(onClick = { choose(Resolution.KEEP_PHONE) }) { Text("Keep Phone") } },
        )
    }
}

@Composable
private fun FarmRow(farm: FarmStatus, resolution: Resolution?, onConflictClick: () -> Unit) {
    val isConflict = farm.action == Action.CONFLICT
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .then(if (isConflict) Modifier.clickable(onClick = onConflictClick) else Modifier)
            .padding(vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text(displayName(farm), style = MaterialTheme.typography.bodyLarge)
            if (isConflict) {
                val choice = when (resolution) {
                    Resolution.KEEP_CLOUD -> "Will keep Steam Cloud"
                    Resolution.KEEP_PHONE -> "Will keep Phone"
                    null -> "Tap to choose which copy to keep"
                }
                Text(choice, style = MaterialTheme.typography.bodySmall)
            }
        }
        SuggestionChip(onClick = { if (isConflict) onConflictClick() }, label = { Text(chipLabel(farm.action)) })
    }
}

private fun displayName(farm: FarmStatus) = farm.farmName ?: farm.farmId

private fun chipLabel(action: Action) = when (action) {
    Action.IN_SYNC -> "In sync"
    Action.DOWNLOAD -> "Will download"
    Action.UPLOAD -> "Will upload"
    Action.CONFLICT -> "Conflict"
}

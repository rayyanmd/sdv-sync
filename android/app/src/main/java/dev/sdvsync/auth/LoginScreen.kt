package dev.sdvsync.auth

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch
import uniffi.sdv_sync_core.GuardKind
import uniffi.sdv_sync_core.SteamCloud

@Composable
fun LoginScreen(vm: LoginViewModel, onLoggedIn: (SteamCloud) -> Unit) {
    val scope = rememberCoroutineScope()
    var user by rememberSaveable { mutableStateOf("") }
    // Not saveable: the password must not end up in the saved instance state.
    var pass by remember { mutableStateOf("") }

    Column(
        modifier = Modifier.fillMaxSize().padding(24.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp, Alignment.CenterVertically),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Text("Sign in to Steam", style = MaterialTheme.typography.headlineSmall)
        OutlinedTextField(
            value = user,
            onValueChange = { user = it },
            label = { Text("Steam username") },
            singleLine = true,
            enabled = !vm.busy,
            modifier = Modifier.fillMaxWidth(),
        )
        OutlinedTextField(
            value = pass,
            onValueChange = { pass = it },
            label = { Text("Password") },
            singleLine = true,
            enabled = !vm.busy,
            visualTransformation = PasswordVisualTransformation(),
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password),
            modifier = Modifier.fillMaxWidth(),
        )
        vm.message?.let { Text(it, color = MaterialTheme.colorScheme.error) }
        if (vm.busy) {
            CircularProgressIndicator()
        } else {
            Button(
                enabled = user.isNotBlank() && pass.isNotEmpty(),
                onClick = {
                    val u = user.trim()
                    val p = pass
                    pass = ""
                    scope.launch { vm.login(u, p)?.let(onLoggedIn) }
                },
            ) { Text("Sign in") }
        }
    }

    vm.guardKind?.let { kind -> GuardDialog(kind, onSubmit = vm::submitGuardCode) }
}

@Composable
private fun GuardDialog(kind: GuardKind, onSubmit: (String?) -> Unit) {
    var code by remember(kind) { mutableStateOf("") }
    val prompt = when (kind) {
        GuardKind.EMAIL -> "Enter the Steam Guard code Steam sent to your email."
        GuardKind.AUTHENTICATOR -> "Enter the code from the Steam Mobile Authenticator, or approve the sign-in in the Steam app."
    }
    AlertDialog(
        onDismissRequest = { onSubmit(null) },
        title = { Text("Steam Guard") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(prompt)
                OutlinedTextField(
                    value = code,
                    onValueChange = { code = it },
                    label = { Text("Code") },
                    singleLine = true,
                )
            }
        },
        confirmButton = {
            TextButton(enabled = code.isNotBlank(), onClick = { onSubmit(code) }) { Text("OK") }
        },
        dismissButton = { TextButton(onClick = { onSubmit(null) }) { Text("Cancel") } },
    )
}

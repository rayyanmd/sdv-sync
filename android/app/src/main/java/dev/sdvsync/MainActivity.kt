package dev.sdvsync

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.viewModels
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.lifecycle.ViewModelProvider
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewmodel.CreationExtras
import dev.sdvsync.auth.LoginScreen
import dev.sdvsync.auth.LoginViewModel
import dev.sdvsync.auth.TokenStore
import uniffi.sdv_sync_core.SteamCloud

/** Thin placeholder: restore the saved session or show login. Task 9 replaces this. */
class MainActivity : ComponentActivity() {
    private val loginVm: LoginViewModel by viewModels {
        object : ViewModelProvider.Factory {
            @Suppress("UNCHECKED_CAST")
            override fun <T : ViewModel> create(modelClass: Class<T>, extras: CreationExtras): T =
                LoginViewModel(TokenStore(applicationContext)) as T
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContent {
            MaterialTheme {
                Surface(modifier = Modifier.fillMaxSize()) {
                    var restoring by remember { mutableStateOf(true) }
                    var signedIn by remember { mutableStateOf<SteamCloud?>(null) }
                    LaunchedEffect(Unit) {
                        signedIn = loginVm.restore()
                        restoring = false
                    }
                    when {
                        restoring -> Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                            CircularProgressIndicator()
                        }
                        signedIn == null -> LoginScreen(loginVm) { cloud -> signedIn = cloud }
                        else -> Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                            Text("Signed in as ${loginVm.signedInUser}")
                        }
                    }
                }
            }
        }
    }
}

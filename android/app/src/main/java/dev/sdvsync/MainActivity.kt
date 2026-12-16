package dev.sdvsync

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.viewModels
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.lifecycle.ViewModel
import androidx.lifecycle.ViewModelProvider
import androidx.lifecycle.viewmodel.CreationExtras
import dev.sdvsync.auth.LoginScreen
import dev.sdvsync.auth.LoginViewModel
import dev.sdvsync.auth.TokenStore
import dev.sdvsync.ui.AndroidSavesFolder
import dev.sdvsync.ui.MainScreen
import dev.sdvsync.ui.MainViewModel
import dev.sdvsync.ui.SteamEngineFactory

/**
 * Login → Main. With a saved token the app opens on Main straight away: every
 * preview/sync signs in afresh, and an expired session sends the user back to Login.
 */
class NavViewModel(tokens: TokenStore) : ViewModel() {
    var signedIn by mutableStateOf(tokens.load() != null)
}

class MainActivity : ComponentActivity() {
    private val factory = object : ViewModelProvider.Factory {
        @Suppress("UNCHECKED_CAST")
        override fun <T : ViewModel> create(modelClass: Class<T>, extras: CreationExtras): T {
            val app = applicationContext
            val tokens = TokenStore(app)
            return when (modelClass) {
                NavViewModel::class.java -> NavViewModel(tokens)
                LoginViewModel::class.java -> LoginViewModel(tokens)
                MainViewModel::class.java -> MainViewModel(AndroidSavesFolder(app), SteamEngineFactory(app, tokens))
                else -> throw IllegalArgumentException(modelClass.name)
            } as T
        }
    }
    private val navVm: NavViewModel by viewModels { factory }
    private val loginVm: LoginViewModel by viewModels { factory }
    private val mainVm: MainViewModel by viewModels { factory }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContent {
            MaterialTheme {
                Surface(modifier = Modifier.fillMaxSize()) {
                    if (navVm.signedIn) {
                        val expired by mainVm.authExpired.collectAsState()
                        LaunchedEffect(expired) {
                            if (expired) {
                                loginVm.sessionExpired()
                                navVm.signedIn = false
                            }
                        }
                        MainScreen(mainVm)
                    } else {
                        LoginScreen(loginVm) { cloud ->
                            // Main opens its own connection for each preview/sync.
                            cloud.close()
                            navVm.signedIn = true
                            mainVm.onSignedIn()
                        }
                    }
                }
            }
        }
    }
}

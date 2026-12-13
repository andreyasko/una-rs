package io.unacms.unars

import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.lifecycle.lifecycleScope
import kotlinx.coroutines.launch

class MainActivity : ComponentActivity() {
    private lateinit var session: AppSessionState

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()

        // The launch extras that pick a server or the fixture are for development tools (`adb shell am start`).
        // Any app may start this exported activity with extras, so a release build takes the server only from
        // the viewer's own settings.
        val launch = intent?.takeIf { BuildConfig.DEBUG }
        val initialUrl = launch?.getStringExtra("server_url")
        val initialFixture = if (launch?.hasExtra("fixture") == true) {
            launch.getBooleanExtra("fixture", false)
        } else {
            null
        }
        val syncStore = if (initialFixture == true) {
            io.unacms.unacore.InMemorySyncStore()
        } else {
            SqliteSyncStore(applicationContext)
        }
        session = AppSessionState(
            context = applicationContext,
            initialServerUrl = initialUrl,
            initialFixtureMode = initialFixture,
            syncStore = syncStore,
        )

        intent?.dataString?.let { deepLink ->
            lifecycleScope.launch { session.handleDeepLink(deepLink) }
        }

        setContent {
            val colors = if (isSystemInDarkTheme()) darkColorScheme() else lightColorScheme()
            MaterialTheme(colorScheme = colors) {
                UnaRootScreen(session = session)
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        intent.dataString?.let { deepLink ->
            lifecycleScope.launch { session.handleDeepLink(deepLink) }
        }
    }

    override fun onResume() {
        super.onResume()
        lifecycleScope.launch {
            session.retryIfNeededOnResume()
        }
    }

    override fun onDestroy() {
        session.shutdown()
        super.onDestroy()
    }
}

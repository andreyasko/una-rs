package io.unacms.unars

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

        val initialUrl = intent?.getStringExtra("server_url")
        val initialFixture = if (intent?.hasExtra("fixture") == true) {
            intent.getBooleanExtra("fixture", false)
        } else {
            null
        }
        session = AppSessionState(
            context = applicationContext,
            initialServerUrl = initialUrl,
            initialFixtureMode = initialFixture,
        )

        setContent {
            val colors = if (isSystemInDarkTheme()) darkColorScheme() else lightColorScheme()
            MaterialTheme(colorScheme = colors) {
                UnaRootScreen(session = session)
            }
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

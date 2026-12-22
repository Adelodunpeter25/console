package com.console.mobile

import android.content.Intent
import android.os.Bundle
import android.util.Log
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import com.console.mobile.core.notification.LocalNotificationPresenter
import com.console.mobile.core.update.AppUpdateManager
import com.console.mobile.core.update.UpdatePromptHost
import com.console.mobile.core.util.LaunchOptions
import com.console.mobile.core.util.urlHostPort
import com.console.mobile.data.account.HarnessControlPlane
import com.console.mobile.data.api.HttpTransport
import com.console.mobile.data.api.OkHttpConsoleApi
import com.console.mobile.data.local.StoredServerAuth
import com.console.mobile.ui.navigation.AppNavGraph
import com.console.mobile.ui.theme.ConsoleTheme
import console.v1.PairDeviceRequest
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch

class MainActivity : ComponentActivity() {
    companion object {
        const val EXTRA_HARNESS_HOST = "com.console.mobile.HARNESS_HOST"
        const val EXTRA_HARNESS_GRANT = "com.console.mobile.HARNESS_GRANT"
        const val EXTRA_HARNESS_CONTROL_PLANE = "com.console.mobile.HARNESS_CONTROL_PLANE"
        const val EXTRA_HARNESS_ACCOUNT = "com.console.mobile.HARNESS_ACCOUNT"
        private const val TAG = "ConsoleHarness"
    }

    private val harnessScope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        // Each handler consumes its extras, so a recreated Activity (rotation,
        // theme change) cannot replay the launch a second time.
        handleNotificationLaunchIntent(intent)
        handleHarnessPairingIntent(intent)
        AppUpdateManager.handleLaunchIntent(intent)
        AppUpdateManager.checkOnStartup()
        // Demo/route extras are read once on a cold start; the nav graph consumes
        // them. onNewIntent deliberately does not re-read them — a relaunch should
        // not yank the user out of whatever screen they are on.
        AppContainer.setLaunchOptions(LaunchOptions.from(intent))
        setContent {
            val context = LocalContext.current
            val configuration = LocalConfiguration.current
            // Theme is dark-only (Console #0a0a0b) but we keep the hook so Phase 2
            // settings can toggle if needed.
            val systemDark = isSystemInDarkTheme()
            val darkTheme = remember(systemDark) { true }

            ConsoleTheme(darkTheme = darkTheme) {
                AppNavGraph()
                UpdatePromptHost()
            }
        }
    }

    override fun onStart() {
        super.onStart()
        AppContainer.eventBus()?.onForeground()
    }

    override fun onStop() {
        AppContainer.eventBus()?.onBackground()
        super.onStop()
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        handleNotificationLaunchIntent(intent)
        handleHarnessPairingIntent(intent)
        AppUpdateManager.handleLaunchIntent(intent)
    }

    override fun onResume() {
        super.onResume()
        AppUpdateManager.onAppForegrounded()
    }

    private fun handleHarnessPairingIntent(intent: Intent?) {
        // MainActivity is exported, so any app could otherwise plant a server.
        if (!BuildConfig.DEBUG) return
        val host = intent?.getStringExtra(EXTRA_HARNESS_HOST)?.trim().orEmpty()
        val grant = intent?.getStringExtra(EXTRA_HARNESS_GRANT)?.trim().orEmpty()
        val controlPlane =
            intent
                ?.getStringExtra(EXTRA_HARNESS_CONTROL_PLANE)
                ?.trim()
                ?.trimEnd('/')
                .orEmpty()
        intent?.removeExtra(EXTRA_HARNESS_HOST)
        intent?.removeExtra(EXTRA_HARNESS_GRANT)
        intent?.removeExtra(EXTRA_HARNESS_CONTROL_PLANE)
        if (controlPlane.isNotEmpty()) HarnessControlPlane.url = controlPlane
        if (intent?.getBooleanExtra(EXTRA_HARNESS_ACCOUNT, false) == true) {
            intent.removeExtra(EXTRA_HARNESS_ACCOUNT)
            HarnessControlPlane.url = "http://127.0.0.1:1"
            AppContainer.accountRepository.useHarnessSession()
        }
        if (host.isEmpty() || grant.isEmpty()) return
        // The shared native library is not shipped for every emulator ABI,
        // and it is only a URL parser here. Accept the two forms the harness
        // emits without depending on it: http(s) and console-iroh://<node-id>.
        val baseUrl =
            host.trim().trimEnd('/').let {
                if (it.startsWith("http://") ||
                    it.startsWith("https://") ||
                    it.startsWith("console-iroh://")
                ) {
                    it
                } else {
                    null
                }
            }
        if (baseUrl == null) {
            Log.e(TAG, "Invalid harness host: " + host)
            return
        }
        harnessScope.launch {
            try {
                // SharedNative (and AuthRepository's normalizer) is absent on
                // some emulator ABIs, so pair through the API with the exact URL
                // the harness validated, then persist the same shape as the
                // normal flow.
                val api =
                    OkHttpConsoleApi(
                        HttpTransport(
                            callClient = AppContainer.httpCallClient,
                            baseUrl = { error("Pairing names its own address") },
                            authToken = { null },
                        ),
                    )
                val paired =
                    api.pairWithUrl(
                        baseUrl,
                        PairDeviceRequest(
                            grant = grant,
                            device_name = "harness-mobile",
                            platform = "android",
                        ),
                    )
                val device = paired.device
                AppContainer.tokenStore.save(
                    baseUrl,
                    StoredServerAuth(
                        token = paired.token,
                        deviceId = device?.id.orEmpty(),
                        deviceName = device?.name.orEmpty(),
                        expiresAt = paired.expires_at,
                    ),
                )
                AppContainer.environmentsRepository.connectUrl(
                    urlHostPort(baseUrl),
                    baseUrl,
                )
                Log.i(TAG, "Paired harness mobile with " + baseUrl)
            } catch (err: Exception) {
                Log.e(TAG, "Harness pairing failed: " + err.message, err)
            }
        }
    }

    private fun handleNotificationLaunchIntent(intent: Intent?) {
        val tid = intent?.getStringExtra(LocalNotificationPresenter.EXTRA_THREAD_ID)?.trim() ?: return
        val serverId =
            intent
                .getStringExtra(LocalNotificationPresenter.EXTRA_SERVER_ID)
                ?.trim()
                ?.takeIf { it.isNotEmpty() }
        if (tid.isNotEmpty() && LocalNotificationPresenter.consumeLaunchToken(this, intent, tid)) {
            // A cold start has no stream yet, so the banner says which server the chat is on.
            serverId?.let { AppContainer.chatServerRouter.noteOwner(tid, it) }
            AppContainer.setPendingOpenFromNotification(tid)
        }
    }
}

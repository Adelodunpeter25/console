package com.console.mobile

import android.app.Application
import androidx.compose.foundation.ComposeFoundationFlags
import androidx.compose.foundation.ExperimentalFoundationApi
import com.console.mobile.core.notification.AppForegroundTracker
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch

class ConsoleApplication : Application() {
    // Holds the background-flush watcher; nothing else lives past onCreate.
    private val appScope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)

    @OptIn(ExperimentalFoundationApi::class)
    override fun onCreate() {
        // Compose 1.10.x enables a new context menu pipeline by default that
        // bypasses LocalTextToolbar. Keep the classic toolbar pipeline so our
        // custom floating Reply/Copy SelectionActionToolbar gets invoked.
        ComposeFoundationFlags.isNewContextMenuEnabled = false
        super.onCreate()
        AppForegroundTracker.register(this)
        AppContainer.initialize(this)
        com.console.mobile.core.diagnostics.CrashReporting.start(this) {
            AppContainer.preferencesStore.crashReportingEnabled
        }
        // Going to background flushes pending draft pushes now: the process may
        // be killed before the debounce fires and the latest typing lost.
        appScope.launch {
            AppForegroundTracker.isForeground.collect { foreground ->
                if (!foreground) AppContainer.chatRepository.flushPendingDrafts()
            }
        }
    }
}

package com.console.mobile.core.notification

import android.content.Context
import android.widget.Toast
import com.console.mobile.data.repo.ChatRepository
import com.console.mobile.data.repo.ChatServerRouter
import com.console.mobile.data.repo.SessionRepository
import com.console.mobile.data.store.AppStateHolder
import com.console.mobile.data.store.MobileTab
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * Applies notification frames from the server-wide event bus: suggestions,
 * unread state, background work, re-attached runs and system banners. The bus
 * coordinator owns the connections; this class owns what a notification means.
 */
class NotificationCoordinator(
    private val context: Context,
    private val chatRepository: ChatRepository,
    private val sessionRepository: SessionRepository,
    private val appStateHolder: AppStateHolder,
    private val router: ChatServerRouter,
) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)

    internal fun handle(
        serverId: String,
        event: console.v1.NotificationEvent,
        /** This server's session events already bring the changed header. */
        headersPushed: Boolean = false,
    ) {
        router.noteOwner(event.session_id, serverId)
        if (event.kind == "suggestions") {
            // Silent: chips for the chat that just finished, no banner.
            chatRepository.setSuggestions(event.session_id, event.items)
            return
        }
        if (event.kind == "resumed") {
            // Silent: an idle session woke itself for finished background
            // work. The old run stream ended, so re-attach to the new run
            // (after a beat, so the old run's sessionEnd lands first).
            scope.launch {
                delay(400)
                chatRepository.attachServerRun(event.session_id)
            }
            return
        }
        if (event.kind == "read_state") {
            // Silent: another device read or unread a chat. Refresh the
            // lists so the dot follows without waiting for the next poll,
            // and drop the banner a read chat no longer warrants.
            LocalNotificationPresenter.clear(context, event.session_id)
            refreshHeader(serverId, event.session_id)
            return
        }
        if (event.kind == "session_deleted") {
            // Silent: the chat was deleted elsewhere or by the
            // settled-chat sweep. Drop it locally, no banner.
            sessionRepository.onSessionDeletedRemotely(event.session_id)
            return
        }
        if (event.kind == "server_updating") {
            // In-app only: the server is restarting on a new build, so the
            // reconnect that follows is expected. No system notification.
            scope.launch { Toast.makeText(context, event.body, Toast.LENGTH_LONG).show() }
            return
        }
        if (event.kind == "browser_tabs") {
            // Silent: the chat's agent browser tabs changed. Bump the tick so
            // the chat screen refetches once instead of polling.
            chatRepository.bumpAgentBrowserTabs()
            return
        }
        if (event.kind == "background_work") {
            // Silent: detached shell started, stopped or finished in the background.
            chatRepository.loadBackgroundWork(event.session_id)
            return
        }
        // Notifications post when the app is in the background or when
        // the user is looking at a different session/tab.
        val isForeground = AppForegroundTracker.isForeground.value
        val viewingSameChat =
            isForeground &&
                appStateHolder.state.value.activeTab == MobileTab.Chat &&
                appStateHolder.state.value.selectedSessionId == event.session_id

        if (!viewingSameChat) {
            // So the unread dot appears on Home at once. A chat on screen gets its
            // header back when it reports itself read.
            if (event.kind == "done" && !headersPushed) refreshHeader(serverId, event.session_id)
            LocalNotificationPresenter.showNotification(
                context,
                event.title,
                event.body,
                event.session_id,
                event.subtitle,
                serverId,
            )
        }
    }

    /** One chat's header, not the whole list: a read only changes that chat. */
    private fun refreshHeader(
        serverId: String,
        sessionId: String,
    ) {
        scope.launch {
            val api = router.apiForServer(serverId) ?: return@launch
            try {
                val header = withContext(Dispatchers.IO) { api.getSessionHeader(sessionId) }
                sessionRepository.applyRemoteSessionHeader(header)
            } catch (e: Exception) {
                if (e is kotlinx.coroutines.CancellationException) throw e
                // The server answered but not with a header: it may predate the route.
                if (e is com.console.mobile.data.api.ApiException) sessionRepository.loadServer(serverId)
            }
        }
    }
}

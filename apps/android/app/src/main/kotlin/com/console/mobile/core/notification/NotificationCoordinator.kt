package com.console.mobile.core.notification

import android.content.Context
import com.console.mobile.data.api.ServerConnections
import com.console.mobile.data.repo.ChatRepository
import com.console.mobile.data.repo.ChatServerRouter
import com.console.mobile.data.repo.NotificationRepository
import com.console.mobile.data.repo.SessionRepository
import com.console.mobile.data.store.AppStateHolder
import com.console.mobile.data.store.EnvironmentsStateHolder
import com.console.mobile.data.store.MobileTab
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch

/**
 * Listens to every saved server's SSE notifications and coordinates app state
 * updates (suggestions, unread state, background work) and system banners.
 * There is one stream per server, so a chat on a server that is not the active
 * one still notifies.
 */
class NotificationCoordinator(
    private val context: Context,
    private val notificationRepository: NotificationRepository,
    private val chatRepository: ChatRepository,
    private val sessionRepository: SessionRepository,
    private val appStateHolder: AppStateHolder,
    private val environmentsState: EnvironmentsStateHolder,
    private val connections: ServerConnections,
    private val router: ChatServerRouter,
) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val streams = mutableMapOf<String, Job>()
    private val streamUrls = mutableMapOf<String, String>()

    fun start() {
        // The stream only carries some changes (reads, deletes, finished runs);
        // polling picks up the rest, like the desktop sidebar does.
        scope.launch {
            while (isActive) {
                delay(SESSION_POLL_MS)
                if (AppForegroundTracker.isForeground.value) {
                    sessionRepository.loadSessions()
                    sessionRepository.loadAllEnvironmentSessions()
                }
            }
        }
        // Keep one stream per saved server, starting and stopping them as
        // servers are added, changed and removed.
        scope.launch {
            environmentsState.state
                .map { state -> state.environments.associate { it.id to it.url.trim().trimEnd('/') } }
                .distinctUntilChanged()
                .collect { desired -> reconcile(desired) }
        }
    }

    private fun reconcile(desired: Map<String, String>) {
        val plan = planStreams(desired, streamUrls)
        for (id in plan.stop) {
            streams.remove(id)?.cancel()
            streamUrls.remove(id)
        }
        val envs = environmentsState.state.value.environments
        connections.sync(envs)
        for (id in plan.start) {
            streamUrls[id] = desired.getValue(id)
            streams[id] = scope.launch { runStream(id) }
        }
    }

    // notifications() is a one-shot callbackFlow: the server closing the SSE
    // connection (idle timeout, restart, brief network drop) completes the flow
    // and collect() simply returns. Reconnect with backoff so the stream stays live.
    private suspend fun runStream(serverId: String) {
        var backoffMs = 1_000L
        while (scope.isActive) {
            val server = connections.get(serverId) ?: return
            try {
                // A push sent while the stream was down is gone, but the server
                // kept the set, so ask for the open chat's again.
                appStateHolder.state.value.selectedSessionId
                    ?.takeIf { router.serverIdFor(it) == serverId }
                    ?.let { chatRepository.loadSuggestions(it) }
                notificationRepository.notifications(server).collect { event ->
                    handle(serverId, event)
                }
                backoffMs = 1_000L // a clean end-of-stream shouldn't escalate
            } catch (e: Exception) {
                if (e is kotlinx.coroutines.CancellationException) throw e
            }
            delay(backoffMs)
            backoffMs = (backoffMs * 2).coerceAtMost(30_000L)
        }
    }

    private fun handle(serverId: String, event: console.v1.NotificationEvent) {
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
            // lists so the dot follows without waiting for the next poll.
            refreshLists()
            return
        }
        if (event.kind == "session_deleted") {
            // Silent: the chat was deleted elsewhere or by the
            // settled-chat sweep. Drop it locally, no banner.
            sessionRepository.onSessionDeletedRemotely(event.session_id)
            return
        }
        if (event.kind == "background_work") {
            // Silent: detached shell started, stopped or finished in the background.
            chatRepository.loadBackgroundWork(event.session_id)
            return
        }
        if (event.kind == "done") {
            // Refresh sessions so the unread dot appears on Home immediately.
            refreshLists()
        }

        // Notifications post when the app is in the background or when
        // the user is looking at a different session/tab.
        val isForeground = AppForegroundTracker.isForeground.value
        val viewingSameChat = isForeground &&
            appStateHolder.state.value.activeTab == MobileTab.Chat &&
            appStateHolder.state.value.selectedSessionId == event.session_id

        if (!viewingSameChat) {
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

    private fun refreshLists() {
        sessionRepository.loadSessions()
        sessionRepository.loadAllEnvironmentSessions()
    }

    private companion object {
        const val SESSION_POLL_MS = 30_000L
    }
}

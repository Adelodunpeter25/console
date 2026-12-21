package com.console.mobile.core.realtime

import android.os.SystemClock
import com.console.mobile.SharedNative
import com.console.mobile.core.notification.NotificationCoordinator
import com.console.mobile.data.api.ApiException
import com.console.mobile.data.api.ConsoleJson
import com.console.mobile.data.api.ServerConnection
import com.console.mobile.data.api.ServerConnections
import com.console.mobile.data.api.ServerStatus
import com.console.mobile.data.model.AutomationEvent
import com.console.mobile.data.model.WebhookEvent
import com.console.mobile.data.repo.AutomationsRepository
import com.console.mobile.data.repo.ChatRepository
import com.console.mobile.data.repo.ChatServerRouter
import com.console.mobile.data.repo.PortsRepository
import com.console.mobile.data.repo.PromptsRepository
import com.console.mobile.data.repo.PullRequestRepository
import com.console.mobile.data.repo.SessionRepository
import com.console.mobile.data.store.AppStateHolder
import com.console.mobile.data.store.EnvironmentsStateHolder
import com.squareup.moshi.Moshi
import com.squareup.wire.WireJsonAdapterFactory
import console.v1.BusEvent
import console.v1.BusReset
import console.v1.NotificationEvent
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.callbackFlow
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import okhttp3.Call
import okhttp3.Callback
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.Response
import java.io.BufferedReader
import java.io.IOException
import java.io.InputStreamReader
import java.util.concurrent.TimeUnit

/** The phone retries sooner than the desktop; the growth is shared policy. */
private const val RECONNECT_BASE_MS = 1_000L

/**
 * One server-wide event stream per saved server (`GET /api/events?since=`).
 *
 * It replaces the notification, automation and webhook streams: every change
 * arrives here, sequenced so a reconnect replays what was missed and a
 * `reset` makes the client refetch once. Session events keep the sidebar and
 * any open chat current; notification frames keep banners and follow-ups.
 */
class EventBusCoordinator(
    private val connections: ServerConnections,
    private val environmentsState: EnvironmentsStateHolder,
    private val cursors: EventBusCursors,
    private val sessionRepository: SessionRepository,
    private val chatRepository: ChatRepository,
    private val automationsRepository: AutomationsRepository,
    private val promptsRepository: PromptsRepository,
    private val portsRepository: PortsRepository,
    private val pullRequestRepository: PullRequestRepository,
    private val notificationCoordinator: NotificationCoordinator,
    private val appStateHolder: AppStateHolder,
    private val router: ChatServerRouter,
    private val deviceIdFor: (String) -> String?,
    private val httpClient: OkHttpClient,
) {
    // The shared client keeps SSE reads open forever; the bus needs an idle
    // timeout so a silently dead connection reconnects instead of looking
    // online indefinitely.
    private val busClient =
        httpClient
            .newBuilder()
            .readTimeout(SharedNative.busIdleTimeoutSeconds(), TimeUnit.SECONDS)
            .build()
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val streams = mutableMapOf<String, Pair<String, Job>>()
    private val versions = mutableMapOf<Triple<String, String, String>, Long>()
    private val headerInFlight = mutableSetOf<String>()
    private val headerQueued = mutableSetOf<String>()
    private var suspended = false
    private val reconnectStartedAt = mutableMapOf<String, Long>()
    private val reconnectFailures = mutableMapOf<String, Int>()

    private val moshi = Moshi.Builder().add(WireJsonAdapterFactory()).build()
    private val busAdapter = moshi.adapter(BusEvent::class.java)
    private val resetAdapter = moshi.adapter(BusReset::class.java)
    private val notificationAdapter = moshi.adapter(NotificationEvent::class.java)

    /**
     * Holds reconciles until [ready] completes, so the first event stream
     * does not connect tokenlessly and flash Unauthorized. The caller bounds
     * the wait; the completion itself always arrives (see AccountRepository).
     */
    private var startupGate: Deferred<Unit>? = null

    fun holdUntilReady(ready: Deferred<Unit>) {
        startupGate = ready
    }

    fun start() {
        scope.launch {
            environmentsState.state
                .map { state -> state.environments.associate { it.id to it.url.trim().trimEnd('/') } }
                .distinctUntilChanged()
                .collect { desired ->
                    startupGate?.await()
                    reconcile(desired)
                }
        }
    }

    /**
     * Re-check the given servers: fetch their lists (the real proof the
     * server, auth and data path work) and reopen their event streams.
     * The list clears the banner even if the stream is still connecting.
     */
    fun retry(serverIds: Collection<String>) {
        val desired =
            environmentsState.state.value.environments.associate {
                it.id to it.url.trim().trimEnd('/')
            }
        for (id in serverIds) {
            reconnectStartedAt.remove(id)
            reconnectFailures.remove(id)
            sessionRepository.markServerReconnecting(id)
            sessionRepository.loadServer(id)
            streams.remove(id)?.second?.cancel()
            versions.keys.removeAll { it.first == id }
        }
        reconcile(desired)
    }

    /** Start, restart or stop a stream so exactly the saved servers have one. */
    private fun reconcile(desired: Map<String, String>) {
        if (suspended) return
        connections.sync(environmentsState.state.value.environments)
        for ((id, stream) in streams.toMap()) {
            if (desired[id] != stream.first) {
                // A different address is a different server sequence: a kept
                // cursor could make the client resume past its events, so
                // drop it and let the next list fetch seed the new one.
                stream.second.cancel()
                streams.remove(id)
                cursors.clear(id)
                versions.keys.removeAll { it.first == id }
            }
        }
        for ((id, url) in desired) {
            if (id !in streams) {
                streams[id] = url to scope.launch { runStream(id, url) }
            }
        }
        for ((id, stream) in streams.toMap()) {
            if (id !in desired) {
                stream.second.cancel()
                streams.remove(id)
            }
        }
        versions.keys.removeAll { it.first !in desired }
    }

    private suspend fun runStream(
        serverId: String,
        url: String,
    ) {
        var backoffMs = RECONNECT_BASE_MS
        while (scope.isActive) {
            val connection = connections.get(serverId)
            if (connection == null) {
                // Removed or re-addressed: reconcile restarts or stops this job.
                delay(500)
                continue
            }
            val deviceId = deviceIdFor(connection.url)
            var failure: Throwable = IOException("Event stream ended")
            // Frames at or below the cursor this connection resumed from are
            // replay, not live: an own-origin replay must still be applied,
            // because the local state it would have echoed may never have
            // seen it (the stream died while the app was backgrounded).
            val replayCutoff = cursors.get(serverId)
            try {
                // No cursor yet is fine: the stream starts from now and the
                // connect handler fetches the list that seeds it.
                busFrames(connection, replayCutoff).collect { frame ->
                    when (frame) {
                        BusFrame.Connected -> {
                            backoffMs = RECONNECT_BASE_MS
                            reconnectStartedAt.remove(serverId)
                            reconnectFailures.remove(serverId)
                            connections.report(serverId, null)
                            sessionRepository.markServerOnline(serverId)
                            onConnected(serverId)
                        }
                        is BusFrame.Event -> {
                            val event = frame.event
                            cursors.note(serverId, event.seq)
                            // Our own write already showed locally; skip its
                            // echo but still advance the cursor. Replayed
                            // own-origin events were missed while disconnected
                            // and must be applied.
                            val replayed = replayCutoff != null && event.seq <= replayCutoff
                            if (replayed || !SharedNative.isOwnOrigin(event.origin, deviceId)) {
                                handle(serverId, event)
                            }
                        }
                        is BusFrame.Reset -> {
                            cursors.reset(serverId, frame.reset.seq)
                            versions.keys.removeAll { it.first == serverId }
                            reconnectStartedAt.remove(serverId)
                            reconnectFailures.remove(serverId)
                            sessionRepository.markServerOnline(serverId)
                            sessionRepository.loadServer(serverId)
                            automationsRepository.loadServer(serverId)
                        }
                    }
                }
                backoffMs = RECONNECT_BASE_MS
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                failure = e
            }
            if (!suspended) {
                connections.report(serverId, failure)
                when (ServerConnections.classify(failure)) {
                    ServerStatus.Unauthorized -> sessionRepository.markServerUnauthorized(serverId)
                    ServerStatus.Offline -> noteReconnectFailure(serverId)
                    else -> {
                        // The server answered, even with an error: reachable.
                        reconnectStartedAt.remove(serverId)
                        reconnectFailures.remove(serverId)
                        sessionRepository.markServerOnline(serverId)
                    }
                }
            }
            delay(backoffMs)
            backoffMs = SharedNative.nextRetryDelayMs(backoffMs)
        }
    }

    /** Count a transport failure; only the grace window makes it Offline. */
    private fun noteReconnectFailure(serverId: String) {
        val now = SystemClock.elapsedRealtime()
        val started = reconnectStartedAt.getOrPut(serverId) { now }
        val failures = (reconnectFailures[serverId] ?: 0) + 1
        reconnectFailures[serverId] = failures
        if (SharedNative.confirmedOffline(failures, now - started)) {
            sessionRepository.markServerOffline(serverId)
        } else {
            sessionRepository.markServerReconnecting(serverId)
        }
    }

    /**
     * The app went to the background. Keep the streams open: completion
     * banners are live frames on this bus, so tearing it down here means a
     * run that finishes while the phone is locked is never announced.
     */
    fun onBackground() {
        if (suspended) return
        suspended = true
        // Do not report connectivity while hidden: a transient drop must not
        // paint the server offline before the user returns.
        reconnectStartedAt.clear()
        reconnectFailures.clear()
    }

    /** The app is back: recheck without counting the time it was hidden. */
    fun onForeground() {
        if (!suspended) return
        suspended = false
        reconnectStartedAt.clear()
        reconnectFailures.clear()
        val desired =
            environmentsState.state.value.environments.associate {
                it.id to it.url.trim().trimEnd('/')
            }
        for (id in desired.keys) {
            sessionRepository.loadServer(id)
            // The phone may have frozen the socket without closing it; reopen
            // from the kept cursor so missed events replay.
            streams.remove(id)?.second?.cancel()
        }
        sessionRepository.resyncOpenChat()
        reconcile(desired)
    }

    /** What the old per-feature streams fetched when their connection opened. */
    private fun onConnected(serverId: String) {
        // A stream with no cursor means no list has landed for this server yet
        // (it was down at launch). Fetch it now; the stream is already open
        // from here on, so nothing after this is missed.
        if (cursors.get(serverId) == null) sessionRepository.loadServer(serverId)
        automationsRepository.loadServer(serverId)
        val selected = appStateHolder.state.value.selectedSessionId
        if (selected != null && router.serverIdFor(selected) == serverId) {
            chatRepository.loadSuggestions(selected)
        }
    }

    private fun handle(
        serverId: String,
        event: BusEvent,
    ) {
        val id = event.id
        when (event.entity) {
            "job" -> ServerSignals.changed(ServerSignals.job(id))
            "mcp_server" -> ServerSignals.changed(ServerSignals.mcpServer(serverId, id))
            "session" -> {
                ServerSignals.changed(ServerSignals.session(id))
                if (!acceptVersion(serverId, "session", id, event.version)) return
                if (event.op == "deleted") {
                    sessionRepository.onSessionDeletedRemotely(id)
                } else {
                    refreshSessionHeader(serverId, id)
                }
            }
            "message" -> {
                // Finalized message arrived; if that chat is open and this
                // device is not streaming it, reload the turns so a prompt
                // sent from another device appears.
                SharedNative.messageSessionId(event.data_)?.let { sessionRepository.refreshOpenChat(it) }
            }
            "project" -> {
                if (acceptVersion(serverId, "project", id, event.version)) {
                    sessionRepository.loadServer(serverId)
                }
            }
            "session_pull_requests" -> {
                if (!acceptVersion(serverId, "session_pull_requests", id, event.version)) return
                pullRequestRepository.refreshSessionPullRequests(serverId, id)
            }
            "session_file_changes" -> {
                if (!acceptVersion(serverId, "session_file_changes", id, event.version)) return
                sessionRepository.loadSessionChanges(id)
            }
            "notification" -> {
                event.data_?.let { data ->
                    scope.launch {
                        val parsed = withContext(Dispatchers.Default) { notificationAdapter.fromJson(data) }
                        parsed?.let { notificationCoordinator.handle(serverId, it) }
                    }
                }
            }
            "automation" -> {
                if (!acceptVersion(serverId, "automation", id, event.version)) return
                event.data_?.let { data ->
                    scope.launch {
                        withContext(Dispatchers.Default) {
                            runCatching { ConsoleJson.decodeFromString(AutomationEvent.serializer(), data) }.getOrNull()
                        }?.let { automationsRepository.applyAutomationEvent(serverId, it.copy(op = event.op)) }
                    }
                }
            }
            "webhook" -> {
                if (!acceptVersion(serverId, "webhook", id, event.version)) return
                event.data_?.let { data ->
                    scope.launch {
                        withContext(Dispatchers.Default) {
                            runCatching { ConsoleJson.decodeFromString(WebhookEvent.serializer(), data) }.getOrNull()
                        }?.let { automationsRepository.applyWebhookEvent(serverId, it.copy(op = event.op)) }
                    }
                }
            }
            "prompt" -> {
                if (!acceptVersion(serverId, "prompt", id, event.version)) return
                promptsRepository.applyPromptEvent(serverId, id, event.op, event.data_)
            }
            "draft" -> {
                if (!acceptVersion(serverId, "draft", id, event.version)) return
                chatRepository.loadDraft(id)
            }
            "port" -> scope.launch { portsRepository.onPortsChanged(serverId) }
        }
    }

    /** One header fetch at a time per chat; a burst collapses into one more. */
    private fun refreshSessionHeader(
        serverId: String,
        sessionId: String,
    ) {
        if (!headerInFlight.add(sessionId)) {
            headerQueued.add(sessionId)
            return
        }
        scope.launch {
            try {
                val connection = connections.get(serverId) ?: return@launch
                val header = withContext(Dispatchers.IO) { connection.api.getSessionHeader(sessionId) }
                withContext(Dispatchers.Main.immediate) {
                    sessionRepository.applyRemoteSessionHeader(header)
                }
            } catch (e: CancellationException) {
                throw e
            } catch (_: Exception) {
            } finally {
                headerInFlight.remove(sessionId)
                if (headerQueued.remove(sessionId)) refreshSessionHeader(serverId, sessionId)
            }
        }
    }

    private fun acceptVersion(
        serverId: String,
        entity: String,
        id: String,
        version: Long,
    ): Boolean {
        val key = Triple(serverId, entity, id)
        if (!SharedNative.acceptVersion(versions[key], version)) return false
        versions[key] = version
        return true
    }

    /**
     * SSE frames for one server's bus. The first successful response emits
     * [BusFrame.Connected]; close-with-cause makes the caller report the
     * server's status and reconnect.
     */
    private fun busFrames(
        connection: ServerConnection,
        since: Long?,
    ): Flow<BusFrame> =
        callbackFlow {
            val baseUrl = connection.baseUrl().trimEnd('/')
            val path = if (since != null) "/api/events?since=$since" else "/api/events"
            val builder =
                Request
                    .Builder()
                    .url("$baseUrl$path")
                    .addHeader("Accept", "text/event-stream")
                    .addHeader("Cache-Control", "no-cache")
            connection.authToken()?.let { builder.addHeader("Authorization", "Bearer $it") }
            val call = busClient.newCall(builder.build())

            val job =
                scope.launch(Dispatchers.IO) {
                    call.enqueue(
                        object : Callback {
                            override fun onFailure(
                                call: Call,
                                e: IOException,
                            ) {
                                close(e)
                            }

                            override fun onResponse(
                                call: Call,
                                response: Response,
                            ) {
                                if (!response.isSuccessful) {
                                    val code = response.code.toString()
                                    response.close()
                                    close(ApiException("Event stream failed ($code)", code))
                                    return
                                }
                                val body = response.body
                                if (body == null) {
                                    response.close()
                                    close(IOException("Event stream had no body"))
                                    return
                                }
                                trySend(BusFrame.Connected)
                                try {
                                    val reader = BufferedReader(InputStreamReader(body.byteStream(), Charsets.UTF_8))
                                    var eventName = ""
                                    val data = StringBuilder()
                                    var line: String?
                                    while (reader.readLine().also { line = it } != null) {
                                        if (call.isCanceled()) break
                                        val raw = line ?: continue
                                        if (raw.isEmpty()) {
                                            dispatchBusFrame(eventName, data.toString())?.let { trySend(it) }
                                            eventName = ""
                                            data.setLength(0)
                                            continue
                                        }
                                        if (raw.startsWith(":")) continue
                                        if (raw.startsWith("event:")) {
                                            eventName = raw.substring(6).trim()
                                        } else if (raw.startsWith("data:")) {
                                            if (data.isNotEmpty()) data.append('\n')
                                            data.append(raw.substring(5).trim())
                                        }
                                    }
                                } catch (_: Exception) {
                                } finally {
                                    response.close()
                                    close()
                                }
                            }
                        },
                    )
                }
            awaitClose {
                job.cancel()
                call.cancel()
            }
        }

    private fun dispatchBusFrame(
        eventName: String,
        data: String,
    ): BusFrame? {
        if (data.isEmpty()) return null
        return when (eventName) {
            "bus", "message", "" -> runCatching { busAdapter.fromJson(data) }.getOrNull()?.let { BusFrame.Event(it) }
            "reset" -> runCatching { resetAdapter.fromJson(data) }.getOrNull()?.let { BusFrame.Reset(it) }
            else -> null
        }
    }
}

private sealed interface BusFrame {
    data object Connected : BusFrame

    data class Event(
        val event: BusEvent,
    ) : BusFrame

    data class Reset(
        val reset: BusReset,
    ) : BusFrame
}

package com.console.mobile.core.realtime

import android.os.SystemClock
import com.console.mobile.SharedNative
import com.console.mobile.core.net.NetworkMonitor
import com.console.mobile.core.notification.NotificationCoordinator
import com.console.mobile.data.api.ApiException
import com.console.mobile.data.api.ConsoleJson
import com.console.mobile.data.api.ServerConnection
import com.console.mobile.data.api.ServerConnections
import com.console.mobile.data.api.ServerStatus
import com.console.mobile.data.model.AutomationEvent
import com.console.mobile.data.model.WebhookEvent
import com.console.mobile.data.repo.AutomationsRepository
import com.console.mobile.data.repo.ChatMoveRepository
import com.console.mobile.data.repo.ChatRepository
import com.console.mobile.data.repo.ChatServerRouter
import com.console.mobile.data.repo.PortsRepository
import com.console.mobile.data.repo.PromptsRepository
import com.console.mobile.data.repo.PullRequestRepository
import com.console.mobile.data.repo.SessionRepository
import com.console.mobile.data.store.AppStateHolder
import com.console.mobile.data.store.EnvironmentsStateHolder
import com.console.mobile.core.net.SyncLog
import com.console.mobile.data.stream.askForPings
import com.console.mobile.data.stream.limitSilence
import com.squareup.moshi.Moshi
import com.squareup.wire.WireJsonAdapterFactory
import console.v1.BusEvent
import console.v1.BusReset
import console.v1.NotificationEvent
import console.v1.SessionHeader
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.buffer
import kotlinx.coroutines.flow.callbackFlow
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.drop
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
private const val RECONNECT_BASE_MS = 250L
private const val RECONNECT_MAX_MS = 10_000L

/**
 * A stream that ends sooner than this does not reset the delay, or a server
 * that accepts and then hangs up would be asked several times a second.
 */
private const val STABLE_STREAM_MS = 10_000L

/** Away for less than this, with a stream that spoke lately, nothing needs reopening. */
private const val SHORT_ABSENCE_MS = 30_000L

/** The server pings every 15 s, so a live stream is never quiet for this long. */
private const val LIVE_STREAM_SILENCE_MS = 20_000L

/** A burst of changes to one chat becomes one header request after this long. */
private const val HEADER_COALESCE_MS = 400L

/** How long after (re)opening a stream its events may still be replayed ones. */
private const val REPLAY_WINDOW_MS = 10_000L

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
    private val chatMoves: ChatMoveRepository,
    private val deviceIdFor: (String) -> String?,
    private val httpClient: OkHttpClient,
    private val onForegrounded: () -> Unit = {},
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
    private var suspendedAt = 0L

    /** When each server's stream last received anything, pings included. */
    private val lastBytesAt = java.util.concurrent.ConcurrentHashMap<String, Long>()

    /** Servers whose session events carry the header, so nothing has to be fetched for them. */
    private val headerServers = mutableSetOf<String>()
    private val automationsLoaded = mutableSetOf<String>()
    private val reconnectStartedAt = mutableMapOf<String, Long>()
    private val reconnectFailures = mutableMapOf<String, Int>()

    private val moshi = Moshi.Builder().add(WireJsonAdapterFactory()).build()
    private val busAdapter = moshi.adapter(BusEvent::class.java)
    private val resetAdapter = moshi.adapter(BusReset::class.java)
    private val headerAdapter = moshi.adapter(SessionHeader::class.java)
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
        scope.launch {
            NetworkMonitor.changes.drop(1).collect { onNetworkChanged() }
        }
    }

    /**
     * The phone got a network, or moved to another one. Sockets opened on the
     * old one are dead even when nothing has told them, so reopen everything
     * from its cursor instead of waiting out a timeout. Also in the background:
     * completion banners arrive on these streams.
     */
    private fun onNetworkChanged() {
        SyncLog.note("network changed; reopening every stream")
        reconnectStartedAt.clear()
        reconnectFailures.clear()
        for ((id, stream) in streams.toMap()) {
            stream.second.cancel()
            connections.renew(id)
            streams[id] = stream.first to scope.launch { runStream(id, stream.first) }
        }
        chatRepository.reattachAllRuns()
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
            // Replayed events look like live ones, so everything that arrives
            // just after opening counts as replay: an own-origin replay must
            // still be applied, because the local state it would have echoed may
            // never have seen it (the reply was lost with the connection).
            val replayCutoff = cursors.get(serverId)
            var openedAt = 0L
            try {
                // No cursor yet is fine: the stream starts from now and the
                // connect handler fetches the list that seeds it.
                busFrames(connection, replayCutoff).collect { frame ->
                    when (frame) {
                        BusFrame.Connected -> {
                            openedAt = SystemClock.elapsedRealtime()
                            SyncLog.note("events $serverId: connected, resuming from $replayCutoff")
                            reconnectStartedAt.remove(serverId)
                            reconnectFailures.remove(serverId)
                            connections.report(serverId, null)
                            sessionRepository.markServerOnline(serverId)
                            chatRepository.retryRunsOn(serverId)
                            onConnected(serverId, resumed = replayCutoff != null)
                        }

                        is BusFrame.Event -> {
                            val event = frame.event
                            cursors.note(serverId, event.seq)
                            // Our own write already showed locally; skip its
                            // echo but still advance the cursor. Replayed
                            // own-origin events were missed while disconnected
                            // and must be applied.
                            val replayed = SystemClock.elapsedRealtime() - openedAt < REPLAY_WINDOW_MS
                            if (replayed || !SharedNative.isOwnOrigin(event.origin, deviceId)) {
                                handle(serverId, event)
                            }
                        }

                        is BusFrame.Reset -> {
                            SyncLog.note("events $serverId: server says events were missed; reloading lists")
                            cursors.reset(serverId, frame.reset.seq)
                            versions.keys.removeAll { it.first == serverId }
                            reconnectStartedAt.remove(serverId)
                            reconnectFailures.remove(serverId)
                            sessionRepository.markServerOnline(serverId)
                            // What was missed is not coming: fetch it all once.
                            sessionRepository.loadServer(serverId, changed = true)
                            automationsRepository.loadServer(serverId)
                            if (router.serverIdFor(
                                    appStateHolder.state.value.selectedSessionId
                                        .orEmpty(),
                                ) == serverId
                            ) {
                                sessionRepository.resyncOpenChat()
                            }
                        }
                    }
                }
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                failure = e
            }
            if (!suspended) {
                connections.report(serverId, failure)
                when (ServerConnections.classify(failure)) {
                    ServerStatus.Unauthorized -> {
                        sessionRepository.markServerUnauthorized(serverId)
                    }

                    ServerStatus.Offline -> {
                        noteReconnectFailure(serverId)
                    }

                    else -> {
                        // The server answered, even with an error: reachable.
                        reconnectStartedAt.remove(serverId)
                        reconnectFailures.remove(serverId)
                        sessionRepository.markServerOnline(serverId)
                    }
                }
            }
            if (openedAt > 0 && SystemClock.elapsedRealtime() - openedAt >= STABLE_STREAM_MS) backoffMs = RECONNECT_BASE_MS
            SyncLog.note(
                if (openedAt > 0) {
                    "events $serverId: dropped after ${(SystemClock.elapsedRealtime() - openedAt) / 1000}s: $failure; retrying in ${backoffMs}ms"
                } else {
                    "events $serverId: could not connect, retrying in ${backoffMs}ms: $failure"
                },
            )
            NetworkMonitor.waitForRetry(backoffMs)
            backoffMs = SharedNative.nextRetryDelayMs(backoffMs).coerceAtMost(RECONNECT_MAX_MS)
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
        suspendedAt = SystemClock.elapsedRealtime()
        SyncLog.note("app went to the background")
        // Do not report connectivity while hidden: a transient drop must not
        // paint the server offline before the user returns.
        reconnectStartedAt.clear()
        reconnectFailures.clear()
    }

    /** The app is back: recheck without counting the time it was hidden. */
    fun onForeground() {
        if (!suspended) return
        suspended = false
        onForegrounded()
        SyncLog.note("app back after ${(SystemClock.elapsedRealtime() - suspendedAt) / 1000}s in the background")
        reconnectStartedAt.clear()
        reconnectFailures.clear()
        val desired =
            environmentsState.state.value.environments.associate {
                it.id to it.url.trim().trimEnd('/')
            }
        val now = SystemClock.elapsedRealtime()
        val shortAbsence = now - suspendedAt < SHORT_ABSENCE_MS
        var allLive = true
        for (id in desired.keys) {
            if (cursors.get(id) == null || sessionRepository.needsLists(id)) sessionRepository.loadServer(id)
            val live = shortAbsence && now - (lastBytesAt[id] ?: 0L) < LIVE_STREAM_SILENCE_MS
            if (live) continue
            allLive = false
            // The phone may have frozen the socket without closing it. Reopening
            // from the kept cursor replays what was missed, or says it cannot
            // (reset), so the lists are only fetched when they are missing.
            streams.remove(id)?.second?.cancel()
            connections.renew(id)
        }
        if (!allLive) sessionRepository.reopenOpenRun()
        reconcile(desired)
    }

    /** What the old per-feature streams fetched when their connection opened. */
    private fun onConnected(
        serverId: String,
        /** Opened from a cursor, so whatever happened since is replayed. */
        resumed: Boolean,
    ) {
        // A stream with no cursor means no list has landed for this server yet
        // (it was down at launch). Fetch it now; the stream is already open
        // from here on, so nothing after this is missed.
        if (cursors.get(serverId) == null || sessionRepository.needsLists(serverId)) sessionRepository.loadServer(serverId)
        chatRepository.noteServerFeatures(serverId)
        chatMoves.refresh(serverId)
        if (automationsLoaded.add(serverId) || !resumed) automationsRepository.loadServer(serverId)
        if (resumed) return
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
            "job" -> {
                ServerSignals.changed(ServerSignals.job(id))
            }

            "mcp_server" -> {
                ServerSignals.changed(ServerSignals.mcpServer(serverId, id))
            }

            "session" -> {
                ServerSignals.changed(ServerSignals.session(id))
                if (!acceptVersion(serverId, "session", id, event.version)) return
                if (event.op == "deleted") {
                    sessionRepository.onSessionDeletedRemotely(id)
                } else {
                    val header = event.data_?.let { data -> runCatching { headerAdapter.fromJson(data) }.getOrNull() }
                    if (header != null && header.id == id) {
                        headerServers.add(serverId)
                        sessionRepository.applyRemoteSessionHeader(header, serverId)
                    } else {
                        // An older server only says that something changed.
                        refreshSessionHeader(serverId, id)
                    }
                    chatMoves.check(serverId, id, working = chatRepository.isRunning(id))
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
                    sessionRepository.loadServer(serverId, changed = true)
                }
            }

            "session_pull_requests" -> {
                if (!acceptVersion(serverId, "session_pull_requests", id, event.version)) return
                pullRequestRepository.refreshSessionPullRequests(serverId, id)
            }

            "session_file_changes" -> {
                if (!acceptVersion(serverId, "session_file_changes", id, event.version)) return
                // Any other chat gets its changes with everything else when it is opened.
                if (appStateHolder.state.value.selectedSessionId == id) sessionRepository.loadSessionChanges(id)
            }

            "notification" -> {
                event.data_?.let { data ->
                    scope.launch {
                        val parsed = withContext(Dispatchers.Default) { notificationAdapter.fromJson(data) }
                        parsed?.let { notificationCoordinator.handle(serverId, it, headersPushed = serverId in headerServers) }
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

            "port" -> {
                scope.launch { portsRepository.onPortsChanged(serverId) }
            }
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
                delay(HEADER_COALESCE_MS)
                headerQueued.remove(sessionId)
                val connection = connections.get(serverId) ?: return@launch
                val header = withContext(Dispatchers.IO) { connection.api.getSessionHeader(sessionId) }
                withContext(Dispatchers.Main.immediate) {
                    sessionRepository.applyRemoteSessionHeader(header, serverId)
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
        callbackFlow<BusFrame> {
            // Both can block: a tunnel being opened, a token being minted.
            val (baseUrl, token) =
                withContext(Dispatchers.IO) { connection.baseUrl().trimEnd('/') to connection.authToken() }
            val path = if (since != null) "/api/events?since=$since" else "/api/events"
            val builder =
                Request
                    .Builder()
                    .url("$baseUrl$path")
                    .addHeader("Accept", "text/event-stream")
                    .addHeader("Cache-Control", "no-cache")
                    .askForPings()
            token?.let { builder.addHeader("Authorization", "Bearer $it") }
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
                                    response.limitSilence()
                                    val reader = BufferedReader(InputStreamReader(body.byteStream(), Charsets.UTF_8))
                                    var eventName = ""
                                    val data = StringBuilder()
                                    var line: String?
                                    while (reader.readLine().also { line = it } != null) {
                                        if (call.isCanceled()) break
                                        lastBytesAt[connection.id] = SystemClock.elapsedRealtime()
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
            // A long replay outruns the main thread, and trySend drops what does not fit.
        }.buffer(Channel.UNLIMITED)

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

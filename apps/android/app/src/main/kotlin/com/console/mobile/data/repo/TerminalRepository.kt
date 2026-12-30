package com.console.mobile.data.repo

import android.os.SystemClock
import com.console.mobile.core.net.NetworkMonitor
import com.console.mobile.core.net.SyncLog
import com.console.mobile.data.api.ServerConnection
import com.console.mobile.data.model.INPUT_FRAME_TAG
import com.console.mobile.data.model.OUTPUT_FRAME_TAG
import com.console.mobile.data.model.TerminalSpawnParams
import com.console.mobile.data.model.buildTerminalWsUrl
import com.console.mobile.data.model.encodeKillFrame
import com.console.mobile.data.model.encodeResizeFrame
import com.console.mobile.data.store.TerminalRecord
import com.console.mobile.data.store.TerminalStateHolder
import com.console.mobile.data.store.TerminalStatus
import com.squareup.moshi.JsonAdapter
import com.squareup.moshi.Moshi
import com.squareup.wire.WireJsonAdapterFactory
import console.v1.TerminalServerMessage
import console.v1.TerminalSpawned
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.Response
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import okio.ByteString
import okio.ByteString.Companion.toByteString
import java.net.URLEncoder
import java.nio.charset.StandardCharsets
import java.util.concurrent.ConcurrentHashMap

interface TerminalSink {
    fun input(data: String)

    fun resize(
        cols: Int,
        rows: Int,
    )

    fun kill()

    fun close()
}

/** Upper bound on how long a terminal may take to spawn before we give up. */
private const val TERMINAL_OPEN_TIMEOUT_MS = 20_000L

/** The server keeps a shell this long after its socket drops, so redialing later is pointless. */
private const val TERMINAL_REATTACH_WINDOW_MS = 60_000L
private val TERMINAL_REDIAL_DELAYS_MS = longArrayOf(500, 1_000, 2_000, 4_000, 8_000)

/** Keystrokes held while the socket is down; far more than anyone types in a minute. */
private const val MAX_HELD_INPUT = 16 * 1024

class TerminalRepository(
    private val servers: SettingsServers,
    private val httpClient: OkHttpClient,
    private val terminalState: TerminalStateHolder,
    private val scope: CoroutineScope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate),
) {
    private val sinks = ConcurrentHashMap<String, TerminalSink>()
    private val openingDeferreds = ConcurrentHashMap<String, CompletableDeferred<TerminalSpawned>>()

    init {
        scope.launch {
            NetworkMonitor.changes.drop(1).collect {
                for (sink in sinks.values.toList()) (sink as? TerminalLink)?.onNetworkChanged()
            }
        }
    }

    suspend fun openTerminal(
        serverId: String,
        projectId: String,
        cwd: String,
        cols: Int = 80,
        rows: Int = 24,
        label: String? = null,
        shell: String? = null,
    ): TerminalSpawned {
        val connection = servers.requireConnection(serverId)
        val cacheKey = "$serverId::$projectId::$cwd"
        val existing = openingDeferreds[cacheKey]
        // Bounded too: the first caller owns cleanup, but a joiner must not be
        // able to hang forever either.
        if (existing != null) return withTimeout(TERMINAL_OPEN_TIMEOUT_MS) { existing.await() }

        val deferred = CompletableDeferred<TerminalSpawned>()
        val wireMoshi: Moshi = Moshi.Builder().add(WireJsonAdapterFactory()).build()
        val serverAdapter = wireMoshi.adapter(TerminalServerMessage::class.java)
        openingDeferreds[cacheKey] = deferred

        val params =
            TerminalSpawnParams(
                cwd = cwd,
                cols = cols,
                rows = rows,
                label = label,
                shell = shell,
                proto = "binary",
            )
        val link = TerminalLink(serverId, projectId, params, serverAdapter, cacheKey, deferred)
        // Never let a failed or silent open leave a dead deferred cached: clean it
        // up on any throw, including our own timeout and a bad URL in newWebSocket.
        return try {
            link.dial(connection)
            withTimeout(TERMINAL_OPEN_TIMEOUT_MS) { deferred.await() }
        } catch (e: Throwable) {
            if (!deferred.isCompleted) {
                openingDeferreds.remove(cacheKey)
                deferred.completeExceptionally(e)
                link.close()
            }
            throw e
        }
    }

    /**
     * One shell on the server and the socket to it. The shell outlives a dropped
     * socket, so a drop redials and reattaches instead of ending the session.
     */
    private inner class TerminalLink(
        private val serverId: String,
        private val projectId: String,
        private val params: TerminalSpawnParams,
        private val serverAdapter: JsonAdapter<TerminalServerMessage>,
        private val cacheKey: String,
        private val opened: CompletableDeferred<TerminalSpawned>,
    ) : TerminalSink {
        @Volatile private var ws: WebSocket? = null

        @Volatile private var id: String? = null

        /** The shell exited, the server gave it up, or the user closed it: no redial. */
        @Volatile private var ended = false

        /** Goes up with every dial, so a late callback of an old socket is ignored. */
        @Volatile private var generation = 0

        @Volatile private var lostAt = 0L

        @Volatile private var redials = 0

        /** The socket is up and the server has confirmed the shell behind it. */
        @Volatile private var attached = false
        private val openedAt = SystemClock.elapsedRealtime()

        @Volatile private var firstOutputLogged = false
        private val heldInput = StringBuilder()

        private fun sinceOpened() = SystemClock.elapsedRealtime() - openedAt

        override fun input(data: String) {
            synchronized(heldInput) {
                if (!attached || ws?.send(inputFrame(data)) != true) {
                    if (!ended && heldInput.length + data.length <= MAX_HELD_INPUT) heldInput.append(data)
                }
            }
        }

        override fun resize(
            cols: Int,
            rows: Int,
        ) {
            ws?.send(encodeResizeFrame(cols, rows))
        }

        override fun kill() {
            ended = true
            ws?.send(encodeKillFrame())
        }

        override fun close() {
            ended = true
            ws?.close(1000, "normal")
        }

        /** Sockets on the network the phone just left are dead even if they do not say so. */
        fun onNetworkChanged() {
            if (attached && !ended) ws?.cancel()
        }

        private fun inputFrame(data: String): ByteString {
            val bytes = data.toByteArray(StandardCharsets.UTF_8)
            val frame = ByteArray(bytes.size + 1)
            frame[0] = INPUT_FRAME_TAG
            System.arraycopy(bytes, 0, frame, 1, bytes.size)
            return frame.toByteString()
        }

        suspend fun dial(connection: ServerConnection) {
            val shell = id
            generation += 1
            val mine = generation
            val request =
                withContext(Dispatchers.IO) {
                    val url = buildTerminalWsUrl(connection.baseUrl(), params)
                    val builder = Request.Builder().url(if (shell == null) url else "$url&session=${URLEncoder.encode(shell, "UTF-8")}")
                    connection.authToken()?.let { builder.addHeader("Authorization", "Bearer $it") }
                    builder.build()
                }
            if (ended || mine != generation) return
            ws = httpClient.newWebSocket(request, listener(mine))
            if (shell == null) SyncLog.note("terminal: dial sent ${sinceOpened()}ms after opening")
        }

        private fun onSpawned(spawned: TerminalSpawned) {
            val again = id != null
            if (!again) SyncLog.note("terminal: shell started ${sinceOpened()}ms after opening")
            id = spawned.id
            lostAt = 0L
            redials = 0
            sinks[spawned.id] = this
            if (again) {
                val size = terminalState.terminals.value[spawned.id]
                terminalState.patch(spawned.id) { it.copy(status = TerminalStatus.Running, error = null) }
                // Rotated while the socket was down.
                if (size != null) resize(size.cols, size.rows)
            } else {
                terminalState.set(
                    spawned.id,
                    TerminalRecord(
                        id = spawned.id,
                        serverId = serverId,
                        projectId = projectId,
                        status = TerminalStatus.Running,
                        pid = spawned.pid,
                        shell = spawned.shell,
                        cwd = spawned.cwd,
                        cols = spawned.cols,
                        rows = spawned.rows,
                    ),
                )
            }
            synchronized(heldInput) {
                attached = true
                if (heldInput.isNotEmpty()) ws?.send(inputFrame(heldInput.toString()))
                heldInput.setLength(0)
            }
            openingDeferreds.remove(cacheKey)
            opened.complete(spawned)
        }

        private fun failOpening(cause: Throwable) {
            ended = true
            openingDeferreds.remove(cacheKey)
            opened.completeExceptionally(cause)
        }

        private fun end(
            status: TerminalStatus,
            error: String? = null,
        ) {
            ended = true
            attached = false
            id?.let { shell -> terminalState.patch(shell) { it.copy(status = status, error = error) } }
        }

        /** The socket is gone without word from the shell. */
        private fun onDropped(cause: Throwable) {
            attached = false
            val shell = id
            if (shell == null) {
                // It can close before "spawned" ever arrives — spawn limit reached,
                // backend restarted, upgrade rejected after accept. Without completing
                // here, openTerminal() waits forever and, worse, the dead deferred stays
                // cached under this project::cwd for every later retry.
                failOpening(cause)
                return
            }
            if (ended) {
                sinks.remove(shell)
                return
            }
            val now = SystemClock.elapsedRealtime()
            if (lostAt == 0L) lostAt = now
            if (now - lostAt >= TERMINAL_REATTACH_WINDOW_MS) {
                end(TerminalStatus.Error, "Connection lost.")
                sinks.remove(shell)
                return
            }
            terminalState.patch(shell) { it.copy(status = TerminalStatus.Spawning) }
            val delayMs = TERMINAL_REDIAL_DELAYS_MS[redials.coerceAtMost(TERMINAL_REDIAL_DELAYS_MS.lastIndex)]
            redials += 1
            scope.launch {
                NetworkMonitor.waitForRetry(delayMs)
                if (ended) return@launch
                try {
                    dial(servers.requireConnection(serverId))
                } catch (e: Exception) {
                    if (e is CancellationException) throw e
                    onDropped(e)
                }
            }
        }

        private fun listener(mine: Int) =
            object : WebSocketListener() {
                private fun current() = mine == generation

                override fun onMessage(
                    webSocket: WebSocket,
                    text: String,
                ) {
                    if (!current()) return
                    // The first message can beat newWebSocket's return.
                    ws = webSocket
                    try {
                        // Control frames arrive as the oneof shape ({"spawned":{...}}).
                        val msg = serverAdapter.fromJson(text) ?: return
                        when (val event = msg.event) {
                            is TerminalServerMessage.Event.Spawned -> {
                                onSpawned(event.value)
                            }

                            is TerminalServerMessage.Event.Exit -> {
                                end(TerminalStatus.Exited)
                            }

                            is TerminalServerMessage.Event.Error -> {
                                val message = event.value.message
                                if (id == null) failOpening(Exception(message)) else end(TerminalStatus.Error, message)
                            }

                            is TerminalServerMessage.Event.Output -> {
                                id?.let { terminalState.appendOutput(it, event.value.data_) }
                            }

                            null -> {
                                // Unknown control frame; binary output keeps flowing.
                            }
                        }
                    } catch (_: Exception) {
                    }
                }

                override fun onMessage(
                    webSocket: WebSocket,
                    bytes: ByteString,
                ) {
                    if (!current() || bytes.size <= 1 || bytes[0] != OUTPUT_FRAME_TAG) return
                    if (!firstOutputLogged) {
                        firstOutputLogged = true
                        SyncLog.note("terminal: first output ${sinceOpened()}ms after opening")
                    }
                    id?.let { terminalState.appendOutput(it, bytes.substring(1).utf8()) }
                }

                override fun onFailure(
                    webSocket: WebSocket,
                    t: Throwable,
                    response: Response?,
                ) {
                    if (current()) onDropped(t)
                }

                // Without this answer a close started by the server never completes.
                override fun onClosing(
                    webSocket: WebSocket,
                    code: Int,
                    reason: String,
                ) {
                    webSocket.close(1000, null)
                }

                override fun onClosed(
                    webSocket: WebSocket,
                    code: Int,
                    reason: String,
                ) {
                    if (current()) onDropped(IllegalStateException("Terminal closed before it finished starting (code $code)."))
                }
            }
    }

    fun write(
        terminalId: String,
        data: String,
    ) {
        sinks[terminalId]?.input(data)
    }

    fun resize(
        terminalId: String,
        cols: Int,
        rows: Int,
    ) {
        terminalState.patch(terminalId) { it.copy(cols = cols, rows = rows) }
        sinks[terminalId]?.resize(cols, rows)
    }

    fun kill(terminalId: String) {
        val sink = sinks.remove(terminalId)
        sink?.kill()
        sink?.close()
        terminalState.remove(terminalId)
    }

    /** Close this server's terminals only; other servers' keep running. */
    fun closeServer(serverId: String) {
        val ids =
            terminalState.terminals.value.values
                .filter { it.serverId == serverId }
                .map { it.id }
        for (id in ids) {
            try {
                sinks.remove(id)?.close()
            } catch (_: Exception) {
            }
            terminalState.remove(id)
        }
        openingDeferreds.keys.filter { it.startsWith("$serverId::") }.forEach { openingDeferreds.remove(it) }
    }

    fun clearAll() {
        for ((_, sink) in sinks) {
            try {
                sink.close()
            } catch (_: Exception) {
            }
        }
        sinks.clear()
        openingDeferreds.clear()
        terminalState.clear()
    }
}

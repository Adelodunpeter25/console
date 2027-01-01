package com.console.mobile.data.stream

import com.console.mobile.core.chat.isAbortError
import com.console.mobile.core.net.NetworkMonitor
import com.console.mobile.data.model.AgentSessionEvent
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.channels.ReceiveChannel
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.consumeAsFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

class RunStreamController(
    val sessionId: String,
    private val deps: Deps,
) {
    interface Deps {
        fun handleEvent(event: AgentSessionEvent)

        /** The server never accepted the prompt; nothing will run and [finalize] is not called. */
        fun onNotSent(message: String)

        fun markError(message: String)

        fun finalize(hadError: Boolean)

        /** The server accepted the run request. */
        fun onRunOpened()

        /** The stream dropped (or came back) while the run goes on. */
        fun onReconnecting(reconnecting: Boolean)

        /** Frames were missed for good (replay gap, or an end never seen); refetch the transcript. */
        fun onStreamReset()

        /** Whether the server recognises a repeated prompt, so trying longer cannot run it twice. */
        suspend fun supportsSafeResend(): Boolean

        fun baseUrl(): String

        fun authToken(): String?

        fun runBodyJson(): String

        fun scope(): kotlinx.coroutines.CoroutineScope
    }

    companion object {
        /** Tries for the prompt itself. A server that cannot spot a repeat gets fewer. */
        const val MAX_SEND_RETRIES = 6
        const val MAX_SEND_RETRIES_OLD_SERVER = 3

        /** Tries after the server refused to let us follow the run (not a dropped connection). */
        const val MAX_REFUSED_ATTACHES = 4
        val RECONNECT_BACKOFF_MS = longArrayOf(1_000, 2_000, 4_000, 8_000, 15_000, 30_000)

        /** Following a run again after a drop: most are over at once, so start almost immediately. */
        private val REATTACH_BACKOFF_MS = longArrayOf(250, 500, 1_000, 2_000, 4_000, 8_000, 10_000)

        /** Sent by the server when the run settled between its check and our subscribe. */
        private const val ALREADY_SETTLED = "Run already settled."
    }

    private var collectJob: Job? = null
    private var reconnectJob: Job? = null
    private var finished = false
    private var userCancelled = false
    private var hadError = false
    private var attempts = 0
    private var refusedAttaches = 0
    private var lastSeq: Long? = null
    private var stream: ChatStreamClient? = null

    /** Set once the server accepted the run POST; before that, errors must re-POST, not attach. */
    private var runStarted = false

    /** A POST broke off with no answer, so the server may have accepted it. */
    private var maybeAccepted = false

    /** The run's own end arrived; a stream that closes without it was cut. */
    private var sawEnd = false

    val isActive: Boolean get() = !finished && !userCancelled

    /** Start a fresh agent run (POST /api/sessions/:id/run). */
    fun startRun(client: ChatStreamClient) {
        stream = client
        // A stopped controller left in the map must not stay inert for the next send.
        userCancelled = false
        finished = false
        runStarted = false
        open { client.startRun(deps.baseUrl(), sessionId, deps.runBodyJson(), deps.authToken()) }
    }

    /** Attach to the server-side active run, replaying events newer than since. */
    fun attach(
        since: Long,
        client: ChatStreamClient,
    ) {
        stream = client
        runStarted = true
        open { client.attach(deps.baseUrl(), sessionId, since, deps.authToken()) }
    }

    /** Follow a run whose stream its launch request already opened. */
    fun adopt(
        outcomes: ReceiveChannel<StreamOutcome>,
        client: ChatStreamClient,
    ) {
        stream = client
        runStarted = true
        open { outcomes.consumeAsFlow() }
    }

    /** Reopen the stream now, from the last frame seen. A prompt still being sent is left alone. */
    fun reopen() {
        val client = stream ?: return
        if (!isActive || !runStarted) return
        reconnectJob?.cancel()
        reconnectJob = null
        attempts = 0
        attach(lastSeq ?: 0, client)
    }

    /** The server is reachable again: skip what is left of the wait before the next try. */
    fun retryNow() {
        if (reconnectJob?.isActive == true) reopen()
    }

    /** User-initiated stop. */
    fun cancel() {
        userCancelled = true
        reconnectJob?.cancel()
        reconnectJob = null
        collectJob?.cancel()
        collectJob = null
    }

    private fun onEvent(
        event: AgentSessionEvent,
        seq: Long?,
    ) {
        if (userCancelled || finished) return
        attempts = 0
        refusedAttaches = 0
        if (seq != null) lastSeq = seq
        when (event.type) {
            "streamReset" -> {
                // Frames the buffer evicted are gone; the refetch covers them and
                // the replayed frames after this dedupe against it by id.
                deps.handleEvent(event)
                deps.onStreamReset()
                return
            }

            "done", "aborted" -> {
                finish(false)
                return
            }

            "sessionEnd" -> {
                sawEnd = true
            }

            "sessionStart", "turnStart" -> {
                sawEnd = false
            }

            "error" -> {
                val message = event.error?.message.orEmpty()
                if (message == ALREADY_SETTLED) {
                    settle()
                    return
                }
                if (!isAbortError(message)) hadError = true
            }
        }
        deps.handleEvent(event)
    }

    private fun onError(
        message: String,
        statusCode: Int?,
    ) {
        if (userCancelled || finished) return
        if (!runStarted) {
            onSendFailed(message, statusCode)
            return
        }
        // 409 = run settled server-side while disconnected -> finish gracefully.
        if (statusCode == 409) {
            settle()
            return
        }
        if (statusCode != null && statusCode in 400..499) {
            refusedAttaches += 1
            if (refusedAttaches >= MAX_REFUSED_ATTACHES) {
                hadError = true
                deps.markError(message)
                finish(true)
                return
            }
        }
        // Everything else is the connection, and the run goes on without us: keep
        // trying until the server says it is over.
        reconnect()
    }

    /**
     * The run POST itself failed, so there is nothing to attach to: send it again.
     * A 409 normally means an earlier run is still active (e.g. just stopped), but
     * after a POST that broke off with no answer it means that one got through,
     * unless the server recognises repeats: then the active run is someone else's.
     */
    private fun onSendFailed(
        message: String,
        statusCode: Int?,
    ) {
        val client = stream ?: return
        if (statusCode == 409 && maybeAccepted) {
            deps.scope().launch {
                val recognisesRepeats = deps.supportsSafeResend()
                if (userCancelled || finished) return@launch
                if (recognisesRepeats) {
                    retrySend(client, message, statusCode)
                } else {
                    deps.onRunOpened()
                    attach(0, client)
                }
            }
            return
        }
        if (statusCode == null || statusCode >= 500) maybeAccepted = true
        retrySend(client, message, statusCode)
    }

    private fun retrySend(
        client: ChatStreamClient,
        message: String,
        statusCode: Int?,
    ) {
        val refused = statusCode != null && statusCode in 400..499 && statusCode !in setOf(401, 408, 409, 429)
        // A plain 500 is the server's own answer; repeating it for a minute only hides the reason.
        val limit = if (statusCode == 500) MAX_SEND_RETRIES_OLD_SERVER else MAX_SEND_RETRIES
        if (refused || attempts >= limit) {
            notSent(message)
            return
        }
        attempts += 1
        val delayMs = RECONNECT_BACKOFF_MS[(attempts - 1).coerceAtMost(RECONNECT_BACKOFF_MS.lastIndex)]
        reconnectJob?.cancel()
        reconnectJob =
            deps.scope().launch {
                NetworkMonitor.waitForRetry(delayMs)
                if (userCancelled || finished) return@launch
                if (attempts > MAX_SEND_RETRIES_OLD_SERVER && !deps.supportsSafeResend()) {
                    notSent(message)
                    return@launch
                }
                if (userCancelled || finished) return@launch
                startRun(client)
            }
    }

    private fun notSent(message: String) {
        if (userCancelled || finished) return
        close()
        deps.onNotSent(message)
    }

    private fun reconnect() {
        val client = stream ?: return
        deps.onReconnecting(true)
        attempts += 1
        val delayMs = REATTACH_BACKOFF_MS[(attempts - 1).coerceAtMost(REATTACH_BACKOFF_MS.lastIndex)]
        com.console.mobile.core.net.SyncLog
            .note("run $sessionId: dropped, retry $attempts in ${delayMs}ms")
        reconnectJob?.cancel()
        reconnectJob =
            deps.scope().launch {
                NetworkMonitor.waitForRetry(delayMs)
                if (userCancelled || finished) return@launch
                // No frame seen yet means no cursor: replay from the start, or
                // whatever was sent before the drop is lost.
                attach(lastSeq ?: 0, client)
            }
    }

    /** The run ended while we were not listening: close it here and fetch what was missed. */
    private fun settle() {
        val missed = !sawEnd
        finish(hadError)
        if (missed) {
            com.console.mobile.core.net.SyncLog
                .note("run $sessionId: ended while not listening; reloading the chat")
            deps.onStreamReset()
        }
    }

    private fun open(flows: () -> Flow<StreamOutcome>) {
        collectJob?.cancel()
        sawEnd = false
        collectJob =
            deps.scope().launch {
                try {
                    // Resolving the address and token can block on the network.
                    val outcomes = withContext(Dispatchers.IO) { flows() }
                    outcomes.collect { outcome ->
                        when (outcome) {
                            is StreamOutcome.Opened -> {
                                val accepted = !runStarted
                                runStarted = true
                                deps.onReconnecting(false)
                                if (accepted) {
                                    attempts = 0
                                    deps.onRunOpened()
                                }
                            }

                            is StreamOutcome.Frame -> {
                                onEvent(outcome.frame.event, outcome.frame.seq)
                            }

                            is StreamOutcome.End -> {
                                onClosed(outcome.end)
                            }

                            is StreamOutcome.Session, is StreamOutcome.Reply -> {}
                        }
                    }
                } catch (e: CancellationException) {
                    // cancel() path — stay inert.
                    throw e
                } catch (e: Exception) {
                    onError(e.message ?: "Network error", null)
                }
            }
    }

    private fun onClosed(end: StreamEnd) {
        if (userCancelled || finished) return
        when (end) {
            is StreamEnd.Failed -> if (sawEnd) finish(hadError) else onError(end.message, end.statusCode)

            // The server closes the stream right after the run's end. A close
            // without one is a restart or a proxy cutting the connection.
            is StreamEnd.Completed -> if (sawEnd) finish(hadError) else onError("The connection closed early.", null)

            is StreamEnd.Aborted -> finish(hadError)
        }
    }

    private fun finish(withError: Boolean) {
        if (finished) return
        close()
        deps.finalize(withError)
    }

    private fun close() {
        finished = true
        reconnectJob?.cancel()
        reconnectJob = null
        collectJob?.cancel()
        collectJob = null
    }
}

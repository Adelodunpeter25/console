package com.console.mobile.data.stream

import com.console.mobile.data.api.ConsoleJson
import com.console.mobile.data.api.getRunStreamPath
import com.console.mobile.data.model.AgentSessionEvent
import com.console.mobile.data.model.BackgroundWorkOutputFrame
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.buffer
import kotlinx.coroutines.flow.callbackFlow
import kotlinx.coroutines.launch
import kotlinx.serialization.json.Json
import okhttp3.Call
import okhttp3.Callback
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import okhttp3.Response
import java.io.BufferedReader
import java.io.IOException
import java.io.InputStreamReader

/**
 * SSE frame emitted by the server. `id:` lines feed `seq` (the resume cursor
 * for `?since=`) and `data:` lines carry AgentSessionEvent JSON. Heartbeat
 * comments (`:`) and blank lines are skipped.
 */
data class SseStreamFrame(
    val seq: Long?,
    val event: AgentSessionEvent,
)

/** Terminal state for a stream. */
sealed interface StreamEnd {
    data object Completed : StreamEnd

    data object Aborted : StreamEnd

    data class Failed(
        val message: String,
        val statusCode: Int? = null,
    ) : StreamEnd
}

class ChatStreamClient(
    private val httpClient: OkHttpClient,
    private val json: Json = ConsoleJson,
) {
    /**
     * Start a run over SSE.
     */
    fun startRun(
        baseUrl: String,
        sessionId: String,
        bodyJson: String,
        authToken: String? = null,
    ): Flow<StreamOutcome> =
        stream(
            url = "${baseUrl.trimEnd('/')}/api/sessions/$sessionId/run",
            method = Method.Post(bodyJson),
            authToken = authToken,
        )

    /**
     * POST /api/sessions/with-prompt?stream=1: a "session" frame with the new
     * chat's header, then its run. An older server answers with JSON instead,
     * which arrives as [StreamOutcome.Reply].
     */
    fun launch(
        baseUrl: String,
        bodyJson: String,
        authToken: String? = null,
    ): Flow<StreamOutcome> =
        stream(
            url = "${baseUrl.trimEnd('/')}/api/sessions/with-prompt?stream=1",
            method = Method.Post(bodyJson),
            authToken = authToken,
            jsonAsReply = true,
        )

    fun attach(
        baseUrl: String,
        sessionId: String,
        since: Long? = null,
        authToken: String? = null,
    ): Flow<StreamOutcome> {
        val url = "${baseUrl.trimEnd('/')}${getRunStreamPath(sessionId, since)}"
        return stream(url = url, method = Method.Get, authToken = authToken)
    }

    /**
     * Live output of a detached shell over SSE. Each emission is one frame;
     * the flow completes when the server closes the stream (the shell is no
     * longer running) and throws if the stream cannot be opened or breaks.
     */
    fun shellOutput(
        baseUrl: String,
        sessionId: String,
        workId: String,
        authToken: String? = null,
    ): Flow<BackgroundWorkOutputFrame> =
        callbackFlow {
            val url = "${baseUrl.trimEnd('/')}/api/sessions/$sessionId/background-work/$workId/output/stream"
            val builder =
                Request
                    .Builder()
                    .url(url)
                    .addHeader("Accept", "text/event-stream")
                    .addHeader("Cache-Control", "no-cache")
                    .get()
            if (authToken != null) builder.addHeader("Authorization", "Bearer $authToken")
            val call = httpClient.newCall(builder.build())

            val job =
                launch(Dispatchers.IO) {
                    call.enqueue(
                        object : Callback {
                            override fun onFailure(
                                call: Call,
                                e: IOException,
                            ) {
                                close(if (call.isCanceled()) null else e)
                            }

                            override fun onResponse(
                                call: Call,
                                response: Response,
                            ) {
                                try {
                                    if (!response.isSuccessful) {
                                        close(IOException("Server returned HTTP ${response.code}"))
                                        return
                                    }
                                    val body = response.body
                                    if (body == null) {
                                        close(IOException("Empty response body"))
                                        return
                                    }
                                    val reader = BufferedReader(InputStreamReader(body.byteStream(), Charsets.UTF_8))
                                    var line: String?
                                    var data = StringBuilder()
                                    while (reader.readLine().also { line = it } != null) {
                                        if (call.isCanceled()) break
                                        when (val current = line?.trim() ?: continue) {
                                            // A blank line terminates one SSE frame; join its
                                            // data lines so a wrapped payload still decodes.
                                            "" -> {
                                                val payload = data.toString()
                                                data = StringBuilder()
                                                if (payload.isNotEmpty()) {
                                                    try {
                                                        trySend(json.decodeFromString<BackgroundWorkOutputFrame>(payload))
                                                    } catch (_: Exception) {
                                                        // a malformed frame is skipped, like the run stream
                                                    }
                                                }
                                            }

                                            else -> {
                                                if (current.startsWith("data:")) {
                                                    if (data.isNotEmpty()) data.append('\n')
                                                    data.append(current.substring(5).trim())
                                                } // other lines: heartbeats, event names
                                            }
                                        }
                                    }
                                    close()
                                } catch (e: Exception) {
                                    close(if (call.isCanceled()) null else e)
                                } finally {
                                    response.close()
                                }
                            }
                        },
                    )
                }

            awaitClose {
                job.cancel()
                call.cancel()
            }
        }.buffer(Channel.UNLIMITED)

    private sealed interface Method {
        data class Post(
            val bodyJson: String,
        ) : Method

        data object Get : Method
    }

    private fun stream(
        url: String,
        method: Method,
        authToken: String?,
        jsonAsReply: Boolean = false,
    ): Flow<StreamOutcome> =
        callbackFlow {
            val builder =
                Request
                    .Builder()
                    .url(url)
                    .addHeader("Accept", "text/event-stream")
                    .addHeader("Cache-Control", "no-cache")
                    .addHeader(StepText.HEADER, "1")
                    .askForPings()
            if (authToken != null) builder.addHeader("Authorization", "Bearer $authToken")
            when (method) {
                is Method.Post -> builder.post(method.bodyJson.toRequestBody("application/json; charset=utf-8".toMediaType()))
                is Method.Get -> builder.get()
            }
            val call = httpClient.newCall(builder.build())

            val job =
                launch(Dispatchers.IO) {
                    call.enqueue(
                        object : Callback {
                            override fun onFailure(
                                call: Call,
                                e: IOException,
                            ) {
                                if (call.isCanceled()) {
                                    trySend(StreamOutcome.End(StreamEnd.Aborted))
                                } else {
                                    trySend(StreamOutcome.End(StreamEnd.Failed(e.message ?: "Network error")))
                                }
                                close()
                            }

                            override fun onResponse(
                                call: Call,
                                response: Response,
                            ) {
                                if (jsonAsReply && response.header("Content-Type")?.startsWith("text/event-stream") != true) {
                                    val body =
                                        try {
                                            response.body?.string().orEmpty()
                                        } catch (_: Exception) {
                                            ""
                                        }
                                    response.close()
                                    trySend(StreamOutcome.Reply(response.code, body))
                                    close()
                                    return
                                }
                                if (!response.isSuccessful) {
                                    val body =
                                        try {
                                            response.body?.string().orEmpty()
                                        } catch (_: Exception) {
                                            ""
                                        }
                                    response.close()
                                    val msg =
                                        if (body.isNotBlank()) {
                                            "Server returned HTTP ${response.code}: $body"
                                        } else {
                                            "Server returned HTTP ${response.code}"
                                        }
                                    trySend(StreamOutcome.End(StreamEnd.Failed(msg, response.code)))
                                    close()
                                    return
                                }
                                trySend(StreamOutcome.Opened)
                                val responseBody = response.body
                                if (responseBody == null) {
                                    response.close()
                                    trySend(StreamOutcome.End(StreamEnd.Failed("Empty response body")))
                                    close()
                                    return
                                }
                                try {
                                    response.limitSilence()
                                    val reader = BufferedReader(InputStreamReader(responseBody.byteStream(), Charsets.UTF_8))
                                    var line: String?
                                    var aborted = false
                                    var lastId: Long? = null
                                    var data = StringBuilder()
                                    var eventName: String? = null
                                    val step = StepText()
                                    while (reader.readLine().also { line = it } != null) {
                                        if (call.isCanceled()) {
                                            aborted = true
                                            break
                                        }
                                        val current = line?.trim() ?: continue
                                        when {
                                            // A blank line terminates one SSE frame; join its
                                            // data lines so a wrapped payload still decodes.
                                            current.isEmpty() -> {
                                                val raw = data.toString()
                                                data = StringBuilder()
                                                val name = eventName
                                                eventName = null
                                                if (raw.isEmpty()) continue
                                                if (name == "session") {
                                                    trySend(StreamOutcome.Session(raw))
                                                    continue
                                                }
                                                try {
                                                    val event = step.restore(json.decodeFromString<AgentSessionEvent>(raw))
                                                    // Fall back to seq from inline id when the event has none.
                                                    trySend(StreamOutcome.Frame(SseStreamFrame(lastId, event)))
                                                } catch (_: Exception) {
                                                    // ignore malformed frame (parity with TS/bridge behavior)
                                                }
                                            }

                                            current.startsWith(":") -> {} // heartbeat comment

                                            // The type is inside the data JSON; only a launch's "session" frame is not an event.
                                            current.startsWith("event:") -> eventName = current.substring(6).trim()

                                            current.startsWith("id:") -> {
                                                lastId = current.substring(3).trim().toLongOrNull()
                                            }

                                            current.startsWith("data:") -> {
                                                if (data.isNotEmpty()) data.append('\n')
                                                data.append(current.substring(5).trim())
                                            }
                                        }
                                    }
                                    trySend(StreamOutcome.End(if (aborted) StreamEnd.Aborted else StreamEnd.Completed))
                                } catch (e: Exception) {
                                    if (!call.isCanceled()) {
                                        trySend(StreamOutcome.End(StreamEnd.Failed(e.message ?: "Stream reading error")))
                                    } else {
                                        trySend(StreamOutcome.End(StreamEnd.Aborted))
                                    }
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
        }.buffer(Channel.UNLIMITED)
}

sealed interface StreamOutcome {
    /** The server accepted the run request — safe to render the user bubble. */
    data object Opened : StreamOutcome

    data class Frame(
        val frame: SseStreamFrame,
    ) : StreamOutcome

    data class End(
        val end: StreamEnd,
    ) : StreamOutcome

    /** A launch's new chat header, sent before its run's frames. */
    data class Session(
        val headerJson: String,
    ) : StreamOutcome

    /** A launch answered with JSON: an error, or an older server that does not stream. */
    data class Reply(
        val code: Int,
        val body: String,
    ) : StreamOutcome
}

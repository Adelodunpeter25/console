package com.console.mobile.data.repo

import com.console.mobile.data.api.ConsoleJson
import com.console.mobile.data.model.Automation
import com.console.mobile.data.model.AutomationEvent
import com.console.mobile.data.model.WebhookEvent
import com.console.mobile.data.model.WebhookSubscription
import java.io.BufferedReader
import java.io.IOException
import java.io.InputStreamReader
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.callbackFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.serialization.builtins.ListSerializer
import okhttp3.Call
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.stateIn
import okhttp3.Callback
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.Response

class AutomationsRepository(
    private val servers: SettingsServers,
    private val httpClient: OkHttpClient,
) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    /** One running stream pair per saved server, with the address it was started against. */
    private val streams = HashMap<String, Pair<String, Job>>()

    private val byServer = MutableStateFlow<Map<String, List<Automation>>>(emptyMap())
    private val webhooksByServer = MutableStateFlow<Map<String, List<WebhookSubscription>>>(emptyMap())

    /** Every server's automations, merged; each carries the id of the chat it belongs to. */
    val automations: StateFlow<List<Automation>> = byServer
        .map { it.values.flatten() }
        .stateIn(scope, SharingStarted.Eagerly, emptyList())
    val webhooks: StateFlow<List<WebhookSubscription>> = webhooksByServer
        .map { it.values.flatten() }
        .stateIn(scope, SharingStarted.Eagerly, emptyList())

    /**
     * Make the running streams match the saved servers: start one for a new
     * server, stop one for a removed server, and restart one whose address
     * changed. A server that did not change is left alone.
     */
    @Synchronized
    fun sync() {
        val desired = servers.ids().associateWith { id -> servers.environment(id)?.url.orEmpty() }
        val running = streams.mapValues { it.value.first }
        val plan = com.console.mobile.core.notification.planStreams(desired, running)
        for (id in plan.stop) {
            streams.remove(id)?.second?.cancel()
            byServer.update { it - id }
            webhooksByServer.update { it - id }
        }
        for (id in plan.start) {
            val url = desired[id] ?: continue
            streams[id] = url to scope.launch {
                launch { watchAutomationsLoop(id) }
                launch { watchWebhooksLoop(id) }
            }
        }
    }

    private suspend fun watchAutomationsLoop(serverId: String) {
        var backoffMs = 1_000L
        while (scope.isActive) {
            try {
                sseEvents(serverId, "/api/automations/stream").collect { (eventName, data) ->
                    when (eventName) {
                        "automations" -> {
                            val list = ConsoleJson.decodeFromString(ListSerializer(Automation.serializer()), data)
                            byServer.update { it + (serverId to list) }
                        }
                        "automation" -> {
                            val ev = ConsoleJson.decodeFromString(AutomationEvent.serializer(), data)
                            applyAutomationEvent(serverId, ev)
                        }
                    }
                }
                backoffMs = 1_000L
            } catch (e: Exception) {
                if (e is CancellationException) throw e
            }
            delay(backoffMs)
            backoffMs = (backoffMs * 2).coerceAtMost(30_000L)
        }
    }

    private suspend fun watchWebhooksLoop(serverId: String) {
        var backoffMs = 1_000L
        while (scope.isActive) {
            try {
                sseEvents(serverId, "/api/webhooks/stream").collect { (eventName, data) ->
                    when (eventName) {
                        "webhooks" -> {
                            val list = ConsoleJson.decodeFromString(ListSerializer(WebhookSubscription.serializer()), data)
                            webhooksByServer.update { it + (serverId to list) }
                        }
                        "webhook" -> {
                            val ev = ConsoleJson.decodeFromString(WebhookEvent.serializer(), data)
                            applyWebhookEvent(serverId, ev)
                        }
                    }
                }
                backoffMs = 1_000L
            } catch (e: Exception) {
                if (e is CancellationException) throw e
            }
            delay(backoffMs)
            backoffMs = (backoffMs * 2).coerceAtMost(30_000L)
        }
    }

    private fun editAutomations(serverId: String, fn: (List<Automation>) -> List<Automation>) {
        byServer.update { it + (serverId to fn(it[serverId].orEmpty())) }
    }

    private fun editWebhooks(serverId: String, fn: (List<WebhookSubscription>) -> List<WebhookSubscription>) {
        webhooksByServer.update { it + (serverId to fn(it[serverId].orEmpty())) }
    }

    private fun applyAutomationEvent(serverId: String, ev: AutomationEvent) {
        if (ev.type == "deleted" || (ev.type == "fired" && ev.automation?.status == "done")) {
            val id = ev.id ?: ev.automation?.id ?: return
            editAutomations(serverId) { list -> list.filterNot { it.id == id } }
            return
        }
        val auto = ev.automation ?: return
        editAutomations(serverId) { list ->
            if (list.any { it.id == auto.id }) list.map { if (it.id == auto.id) auto else it }
            else list + auto
        }
    }

    private fun applyWebhookEvent(serverId: String, ev: WebhookEvent) {
        if (ev.type == "deleted" || (ev.type == "fired" && ev.subscription?.status == "done")) {
            val id = ev.id ?: ev.subscription?.id ?: return
            editWebhooks(serverId) { list -> list.filterNot { it.id == id } }
            return
        }
        val sub = ev.subscription ?: return
        editWebhooks(serverId) { list ->
            if (list.any { it.id == sub.id }) list.map { if (it.id == sub.id) sub else it }
            else list + sub
        }
    }

    private fun ownerOfAutomation(id: String): String? =
        byServer.value.entries.firstOrNull { (_, l) -> l.any { it.id == id } }?.key

    private fun ownerOfWebhook(id: String): String? =
        webhooksByServer.value.entries.firstOrNull { (_, l) -> l.any { it.id == id } }?.key

    fun pauseAutomation(id: String) {
        val serverId = ownerOfAutomation(id) ?: return
        scope.launch {
            runCatching { servers.requireConnection(serverId).api.pauseAutomation(id) }.onSuccess { updated ->
                applyAutomationEvent(serverId, AutomationEvent(type = "paused", automation = updated, id = id))
            }
        }
    }

    fun resumeAutomation(id: String) {
        val serverId = ownerOfAutomation(id) ?: return
        scope.launch {
            runCatching { servers.requireConnection(serverId).api.resumeAutomation(id) }.onSuccess { updated ->
                applyAutomationEvent(serverId, AutomationEvent(type = "resumed", automation = updated, id = id))
            }
        }
    }

    fun deleteAutomation(id: String) {
        val serverId = ownerOfAutomation(id) ?: return
        scope.launch {
            runCatching { servers.requireConnection(serverId).api.deleteAutomation(id) }.onSuccess {
                editAutomations(serverId) { list -> list.filterNot { it.id == id } }
            }
        }
    }

    fun deleteWebhook(id: String) {
        val serverId = ownerOfWebhook(id) ?: return
        scope.launch {
            runCatching { servers.requireConnection(serverId).api.deleteWebhook(id) }.onSuccess {
                editWebhooks(serverId) { list -> list.filterNot { it.id == id } }
            }
        }
    }

    private fun sseEvents(serverId: String, path: String): Flow<Pair<String, String>> = callbackFlow {
        val connection = servers.requireConnection(serverId)
        val baseUrl = connection.baseUrl().trimEnd('/')
        val reqBuilder = Request.Builder()
            .url("$baseUrl$path")
            .addHeader("Accept", "text/event-stream")
            .addHeader("Cache-Control", "no-cache")
        connection.authToken()?.let { reqBuilder.addHeader("Authorization", "Bearer $it") }

        val call = httpClient.newCall(reqBuilder.build())
        val job = launch(Dispatchers.IO) {
            call.enqueue(object : Callback {
                override fun onFailure(call: Call, e: IOException) {
                    close()
                }

                override fun onResponse(call: Call, response: Response) {
                    if (!response.isSuccessful) {
                        response.close()
                        close()
                        return
                    }
                    val body = response.body
                    if (body == null) {
                        response.close()
                        close()
                        return
                    }
                    try {
                        val reader = BufferedReader(InputStreamReader(body.byteStream(), Charsets.UTF_8))
                        var currentEvent = ""
                        val dataBuf = StringBuilder()
                        var line: String?
                        while (reader.readLine().also { line = it } != null) {
                            if (call.isCanceled()) break
                            val rawLine = line ?: continue
                            if (rawLine.isEmpty()) {
                                if (currentEvent.isNotEmpty() && dataBuf.isNotEmpty()) {
                                    trySend(currentEvent to dataBuf.toString())
                                }
                                currentEvent = ""
                                dataBuf.setLength(0)
                                continue
                            }
                            if (rawLine.startsWith(":")) continue
                            if (rawLine.startsWith("event:")) {
                                currentEvent = rawLine.substring(6).trim()
                            } else if (rawLine.startsWith("data:")) {
                                if (dataBuf.isNotEmpty()) dataBuf.append('\n')
                                dataBuf.append(rawLine.substring(5).trim())
                            }
                        }
                    } catch (_: Exception) {
                    } finally {
                        response.close()
                        close()
                    }
                }
            })
        }
        awaitClose {
            job.cancel()
            call.cancel()
        }
    }
}

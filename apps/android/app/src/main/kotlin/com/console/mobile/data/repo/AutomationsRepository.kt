package com.console.mobile.data.repo

import com.console.mobile.data.model.Automation
import com.console.mobile.data.model.AutomationEvent
import com.console.mobile.data.model.WebhookEvent
import com.console.mobile.data.model.WebhookSubscription
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

class AutomationsRepository(
    private val servers: SettingsServers,
) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    private val byServer = MutableStateFlow<Map<String, List<Automation>>>(emptyMap())
    private val webhooksByServer = MutableStateFlow<Map<String, List<WebhookSubscription>>>(emptyMap())

    /** Every server's automations, merged; each carries the id of the chat it belongs to. */
    val automations: StateFlow<List<Automation>> =
        byServer
            .map { it.values.flatten() }
            .stateIn(scope, SharingStarted.Eagerly, emptyList())
    val webhooks: StateFlow<List<WebhookSubscription>> =
        webhooksByServer
            .map { it.values.flatten() }
            .stateIn(scope, SharingStarted.Eagerly, emptyList())

    /** Fetch a server's automation and webhook lists (the old stream snapshot). */
    fun loadServer(serverId: String) {
        scope.launch {
            val api = servers.api(serverId) ?: return@launch
            launch {
                runCatching { withContext(Dispatchers.IO) { api.getAutomations() } }
                    .onSuccess { list -> byServer.update { it + (serverId to list) } }
            }
            runCatching { withContext(Dispatchers.IO) { api.getWebhooks() } }
                .onSuccess { list -> webhooksByServer.update { it + (serverId to list) } }
        }
    }

    private fun editAutomations(
        serverId: String,
        fn: (List<Automation>) -> List<Automation>,
    ) {
        byServer.update { it + (serverId to fn(it[serverId].orEmpty())) }
    }

    private fun editWebhooks(
        serverId: String,
        fn: (List<WebhookSubscription>) -> List<WebhookSubscription>,
    ) {
        webhooksByServer.update { it + (serverId to fn(it[serverId].orEmpty())) }
    }

    fun applyAutomationEvent(
        serverId: String,
        ev: AutomationEvent,
    ) {
        if (ev.op == "deleted") {
            val id = ev.id ?: ev.automation?.id ?: return
            editAutomations(serverId) { list -> list.filterNot { it.id == id } }
            return
        }
        val auto = ev.automation ?: return
        editAutomations(serverId) { list ->
            if (list.any { it.id == auto.id }) {
                list.map { if (it.id == auto.id) auto else it }
            } else {
                list + auto
            }
        }
    }

    fun applyWebhookEvent(
        serverId: String,
        ev: WebhookEvent,
    ) {
        if (ev.op == "deleted") {
            val id = ev.id ?: ev.subscription?.id ?: return
            editWebhooks(serverId) { list -> list.filterNot { it.id == id } }
            return
        }
        val sub = ev.subscription ?: return
        editWebhooks(serverId) { list ->
            if (list.any { it.id == sub.id }) {
                list.map { if (it.id == sub.id) sub else it }
            } else {
                list + sub
            }
        }
    }

    private fun ownerOfAutomation(id: String): String? =
        byServer.value.entries
            .firstOrNull { (_, l) -> l.any { it.id == id } }
            ?.key

    private fun ownerOfWebhook(id: String): String? =
        webhooksByServer.value.entries
            .firstOrNull { (_, l) -> l.any { it.id == id } }
            ?.key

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
}

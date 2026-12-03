package com.console.mobile.data.repo

import com.console.mobile.data.local.PreferencesStore
import com.console.mobile.data.store.AppStateHolder
import com.console.mobile.data.store.AuthStateHolder
import com.console.mobile.data.store.ChatStateHolder
import com.console.mobile.data.store.Environment
import com.console.mobile.data.store.EnvironmentsState
import com.console.mobile.data.store.EnvironmentsStateHolder
import com.console.mobile.data.store.FsStateHolder
import com.console.mobile.data.store.IntegrationsStateHolder
import com.console.mobile.data.store.McpStateHolder
import com.console.mobile.data.store.ProjectStateHolder
import com.console.mobile.data.store.ProviderStateHolder
import com.console.mobile.data.store.SessionStateHolder
import com.console.mobile.data.store.TerminalStateHolder
import com.console.mobile.data.store.UsageStateHolder
import java.util.UUID

class EnvironmentsRepository(
    private val preferencesStore: PreferencesStore,
    private val environmentsState: EnvironmentsStateHolder,
    private val appState: AppStateHolder,
    private val chatState: ChatStateHolder,
    private val sessionState: SessionStateHolder,
    private val projectState: ProjectStateHolder,
    private val providerState: ProviderStateHolder,
    private val authState: AuthStateHolder,
    private val fsState: FsStateHolder,
    private val usageState: UsageStateHolder,
    private val mcpState: McpStateHolder,
    private val integrationsState: IntegrationsStateHolder,
    private val terminalState: TerminalStateHolder,
    private val onBackendUrlChanged: (String?) -> Unit = {},
    /** Chats whose server went away, so their runs and local state can be dropped. */
    private val onChatsGone: (List<String>) -> Unit = {},
) {
    init {
        val (persistedEnvs, persistedActiveId) = preferencesStore.loadEnvironments()
        environmentsState.set(
            EnvironmentsState(
                environments = persistedEnvs,
                activeId = persistedActiveId,
            ),
        )
        val activeUrl = persistedEnvs.firstOrNull { it.id == persistedActiveId }?.url
        appState.setBackendUrl(activeUrl)
    }

    fun addEnvironment(name: String, rawUrl: String): Environment {
        val trimmedName = name.trim()
        val url = rawUrl.trim().trimEnd('/')
        val currentEnvs = environmentsState.state.value.environments
        val env = Environment(
            id = "env_" + UUID.randomUUID().toString().take(6),
            name = trimmedName,
            url = url,
        )
        val next = currentEnvs + env
        environmentsState.set(
            environmentsState.state.value.copy(
                environments = next,
                activeId = env.id,
            ),
        )
        preferencesStore.saveEnvironments(next, env.id)
        applyActive(env.url)
        return env
    }

    /**
     * Point the app at a server, reusing its environment if it already has
     * one.
     *
     * Used after pairing: the pairing URL named the server, and a device
     * token is only valid on the machine that issued it, so the app has to
     * end up pointed at that machine. An existing environment for the same
     * address is reused rather than duplicated.
     */
    fun activateUrl(name: String, rawUrl: String): Environment {
        val url = rawUrl.trim().trimEnd('/')
        val current = environmentsState.state.value
        val existing = current.environments.firstOrNull { it.url.trimEnd('/') == url }
        if (existing != null) {
            activateEnvironment(existing.id)
            return existing
        }
        return addEnvironment(name, url)
    }

    /**
     * Keep a server in the list without pointing the app at it.
     *
     * The add sheet saves the server before it connects: a failed pairing
     * must not lose the entry the user typed, and the sheet itself stays
     * open until the connection actually works. An existing environment
     * for the same address is reused rather than duplicated, and neither
     * the active environment nor any server state is touched.
     */
    fun saveEnvironment(name: String, rawUrl: String): Environment {
        val url = rawUrl.trim().trimEnd('/')
        val current = environmentsState.state.value
        current.environments.firstOrNull { it.url.trimEnd('/') == url }?.let { return it }
        val env = Environment(
            id = "env_" + UUID.randomUUID().toString().take(6),
            name = name.trim(),
            url = url,
        )
        val next = current.environments + env
        environmentsState.set(current.copy(environments = next))
        preferencesStore.saveEnvironments(next, current.activeId)
        return env
    }

    fun activateEnvironment(id: String) {
        val current = environmentsState.state.value
        val target = current.environments.firstOrNull { it.id == id } ?: return
        // Nothing is cleared: every server's data is held under its own id.
        environmentsState.set(current.copy(activeId = id))
        preferencesStore.saveEnvironments(current.environments, id)
        applyActive(target.url)
    }

    fun removeEnvironment(id: String) {
        val current = environmentsState.state.value
        val wasActive = current.activeId == id
        val nextEnvs = current.environments.filter { it.id != id }
        val nextActiveId = if (wasActive) nextEnvs.firstOrNull()?.id else current.activeId

        forgetChatsOf(id)
        forgetServerData(id)
        appState.state.value.selectedSessionId
            ?.takeIf { selected -> selected in goneChatIds(id) }
            ?.let { appState.clearSelections() }
        projectState.removeServer(id)
        environmentsState.set(
            current.copy(
                environments = nextEnvs,
                activeId = nextActiveId,
                probes = current.probes - id,
            ),
        )
        preferencesStore.saveEnvironments(nextEnvs, nextActiveId)
        val nextUrl = nextEnvs.firstOrNull { it.id == nextActiveId }?.url
        applyActive(nextUrl)
    }

    fun updateEnvironment(id: String, name: String? = null, url: String? = null) {
        val current = environmentsState.state.value
        val old = current.environments.firstOrNull { it.id == id } ?: return
        val newUrl = url?.trim()?.trimEnd('/') ?: old.url
        val newName = name?.trim() ?: old.name
        val isActive = current.activeId == id
        val urlChanged = isActive && newUrl != old.url

        if (urlChanged) {
            // A new address may be a different machine, so what was held for the old one goes.
            forgetChatsOf(id)
            forgetServerData(id)
            projectState.removeServer(id)
        }

        val updated = current.environments.map {
            if (it.id == id) it.copy(name = newName, url = newUrl) else it
        }
        environmentsState.set(current.copy(environments = updated))
        preferencesStore.saveEnvironments(updated, current.activeId)
        if (isActive) {
            applyActive(newUrl)
        }
    }

    fun deactivate() {
        onChatsGone(chatState.sessions.value.keys.toList())
        chatState.clearAll()
        sessionState.clearAll()
        appState.clearSelections()
        resetServerState()
        projectState.clear()
        preferencesStore.saveEnvironments(emptyList(), null)
        preferencesStore.backendUrl = null
        environmentsState.set(EnvironmentsState(environments = emptyList(), activeId = null))
        applyActive(null)
    }

    /** Drop everything held for one server: its providers, auth, files, usage, MCP and integrations. */
    private fun forgetServerData(serverId: String) {
        providerState.remove(serverId)
        authState.remove(serverId)
        fsState.remove(serverId)
        usageState.remove(serverId)
        mcpState.remove(serverId)
        integrationsState.remove(serverId)
    }

    /** Drop everything held for every server, when the last one is removed. */
    private fun resetServerState() {
        sessionState.removeNewChatViews()
        providerState.clear()
        authState.clear()
        fsState.clear()
        usageState.clear()
        mcpState.clear()
        integrationsState.clear()
        terminalState.clear()
    }

    private fun goneChatIds(envId: String): Set<String> =
        projectState.state.value.sessionsOf(envId).map { it.id }.toSet()

    /** Forget the chats a server owns: stop their runs and drop their local state. */
    private fun forgetChatsOf(envId: String) {
        val ids = goneChatIds(envId).toList()
        if (ids.isEmpty()) return
        onChatsGone(ids)
        ids.forEach { sessionState.remove(it) }
    }

    private fun applyActive(url: String?) {
        appState.setBackendUrl(url)
        onBackendUrlChanged(url)
    }
}

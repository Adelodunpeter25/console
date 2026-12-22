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
import com.console.mobile.data.store.NewChatDraftStore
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
    private val newChatPicks: NewChatDraftStore? = null,
    private val projectState: ProjectStateHolder,
    private val providerState: ProviderStateHolder,
    private val authState: AuthStateHolder,
    private val fsState: FsStateHolder,
    private val usageState: UsageStateHolder,
    private val mcpState: McpStateHolder,
    private val integrationsState: IntegrationsStateHolder,
    private val terminalState: TerminalStateHolder,
    /** The saved servers changed: load what the named ones need (none after a removal). */
    private val onServersChanged: (List<String>) -> Unit = {},
    /** The same server is reached at another address now: drop only what is bound to the old one. */
    private val onServerMoved: (String) -> Unit = {},
    /** A server was removed or re-addressed: drop what is bound to it (tunnels, runs). */
    private val onServerGone: (String) -> Unit = {},
    /** Chats whose server went away, so their runs and local state can be dropped. */
    private val onChatsGone: (List<String>) -> Unit = {},
) {
    init {
        val saved = preferencesStore.loadEnvironments()
        environmentsState.set(EnvironmentsState(environments = saved))
        // A remembered home filter naming a server that is no longer saved
        // would empty the home list; forget it instead.
        if (projectState.state.value.envFilter
                ?.let { id -> saved.none { it.id == id } } == true
        ) {
            projectState.setEnvFilter(null)
        }
    }

    fun addEnvironment(
        name: String,
        rawUrl: String,
    ): Environment {
        val url = rawUrl.trim().trimEnd('/')
        val env =
            Environment(
                id = "env_" + UUID.randomUUID().toString().take(6),
                name = name.trim(),
                url = url,
            )
        val next = environmentsState.state.value.environments + env
        environmentsState.set(environmentsState.state.value.copy(environments = next))
        preferencesStore.saveEnvironments(next)
        onServersChanged(listOf(env.id))
        return env
    }

    /**
     * Save a server, reusing its environment if the address is already saved.
     * Used after pairing: the pairing URL named the server, and an existing
     * environment for the same address is reused rather than duplicated.
     */
    fun connectUrl(
        name: String,
        rawUrl: String,
    ): Environment {
        val url = rawUrl.trim().trimEnd('/')
        val existing =
            environmentsState.state.value.environments
                .firstOrNull { it.url.trimEnd('/') == url }
        if (existing != null) {
            onServersChanged(listOf(existing.id))
            return existing
        }
        return addEnvironment(name, url)
    }

    /**
     * Keep a server in the list before it is connected: a failed pairing must
     * not lose the entry the user typed. An existing environment for the same
     * address is reused rather than duplicated. Nothing is loaded yet.
     */
    fun saveEnvironment(
        name: String,
        rawUrl: String,
    ): Environment {
        val url = rawUrl.trim().trimEnd('/')
        val current = environmentsState.state.value
        current.environments.firstOrNull { it.url.trimEnd('/') == url }?.let { return it }
        val env =
            Environment(
                id = "env_" + UUID.randomUUID().toString().take(6),
                name = name.trim(),
                url = url,
            )
        val next = current.environments + env
        environmentsState.set(current.copy(environments = next))
        preferencesStore.saveEnvironments(next)
        return env
    }

    fun removeEnvironment(id: String) {
        val current = environmentsState.state.value
        val nextEnvs = current.environments.filter { it.id != id }

        forgetChatsOf(id)
        forgetServerData(id)
        appState.state.value.selectedSessionId
            ?.takeIf { selected -> selected in goneChatIds(id) }
            ?.let { appState.clearSelections() }
        projectState.removeServer(id)
        environmentsState.set(current.copy(environments = nextEnvs, probes = current.probes - id))
        preferencesStore.saveEnvironments(nextEnvs)
        onServerGone(id)
        onServersChanged(emptyList())
    }

    fun updateEnvironment(
        id: String,
        name: String? = null,
        url: String? = null,
        /** True when [url] is another way to the same server, so its chats still hold. */
        sameServer: Boolean = false,
    ) {
        val current = environmentsState.state.value
        val old = current.environments.firstOrNull { it.id == id } ?: return
        val newUrl = url?.trim()?.trimEnd('/') ?: old.url
        val newName = name?.trim() ?: old.name
        val urlChanged = newUrl != old.url
        if (!urlChanged && newName == old.name) return

        if (urlChanged && sameServer) {
            onServerMoved(id)
        } else if (urlChanged) {
            // A new address may be a different machine, so what was held for the old one goes.
            forgetChatsOf(id)
            forgetServerData(id)
            projectState.removeServer(id)
            onServerGone(id)
        }

        val updated =
            current.environments.map {
                if (it.id == id) it.copy(name = newName, url = newUrl) else it
            }
        environmentsState.set(current.copy(environments = updated))
        preferencesStore.saveEnvironments(updated)
        if (urlChanged) onServersChanged(listOf(id))
    }

    fun deactivate() {
        onChatsGone(
            chatState.sessions.value.keys
                .toList(),
        )
        chatState.clearAll()
        sessionState.clearAll()
        newChatPicks?.clear()
        appState.clearSelections()
        resetServerState()
        projectState.clear()
        preferencesStore.saveEnvironments(emptyList())
        environmentsState.set(EnvironmentsState(environments = emptyList()))
        onServersChanged(emptyList())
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
        newChatPicks?.clear()
        providerState.clear()
        authState.clear()
        fsState.clear()
        usageState.clear()
        mcpState.clear()
        integrationsState.clear()
        terminalState.clear()
    }

    private fun goneChatIds(envId: String): Set<String> =
        projectState.state.value
            .sessionsOf(envId)
            .map { it.id }
            .toSet()

    /** Forget the chats a server owns: stop their runs and drop their local state. */
    private fun forgetChatsOf(envId: String) {
        val ids = goneChatIds(envId).toList()
        if (ids.isEmpty()) return
        onChatsGone(ids)
        ids.forEach { sessionState.remove(it) }
    }
}

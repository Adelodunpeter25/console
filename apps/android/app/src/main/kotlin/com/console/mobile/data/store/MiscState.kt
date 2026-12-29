package com.console.mobile.data.store

import console.v1.FsTreeEntry
import console.v1.GitHubAuthStatus
import console.v1.ProviderAuthStatus
import console.v1.ProviderCredentialStatus
import console.v1.SttStatus
import console.v1.UsageReport
import console.v1.UsageStats
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.serialization.Serializable
import console.v1.McpServerStatus as McpServerEntry

data class AuthState(
    val status: Map<String, ProviderAuthStatus>? = null,
    val loading: Boolean = false,
    val loggingIn: String? = null,
    val error: String? = null,
    val projectIds: Map<String, String?> = emptyMap(),
    val savingProjectId: Boolean = false,
    /** GitHub git credential (a personal access token, not a chat provider). */
    val github: GitHubAuthStatus? = null,
    /** True while a token is being validated or removed. */
    val githubBusy: Boolean = false,
    /**
     * Pasted provider API keys, keyed by provider id. Carries only whether a
     * key exists and where it came from — never the key, which lives on the
     * server and is not readable through any endpoint.
     */
    val providerCredentials: Map<String, ProviderCredentialStatus> = emptyMap(),
    /** Provider ids with a key write or removal in flight. */
    val credentialsBusy: Set<String> = emptySet(),
    /** The (provider, id) account Use/Remove action in flight, if any. */
    val accountBusy: Pair<String, String>? = null,
    /**
     * Speech-to-text credential state. A pair (Cloudflare account ID + API
     * token) for a server-side Whisper model, not a chat provider key. The
     * status carries no token — one API read can't leak it.
     */
    val sttStatus: SttStatus? = null,
    /** True while the pair is being saved or removed. */
    val sttBusy: Boolean = false,
)

/** Every server's auth, credential and speech-to-text state, side by side. */
class AuthStateHolder {
    val slices = PerServerState(AuthState())

    fun stateOf(serverId: String?): AuthState = slices.get(serverId)

    fun flowFor(serverId: String?): kotlinx.coroutines.flow.Flow<AuthState> = slices.flowFor(serverId)

    fun patch(
        serverId: String,
        fn: (AuthState) -> AuthState,
    ) = slices.patch(serverId, fn)

    fun remove(serverId: String) = slices.remove(serverId)

    fun clear() = slices.clear()
}

data class FsState(
    val browsePath: String? = null,
    val browseEntries: List<FsTreeEntry> = emptyList(),
    val browsing: Boolean = false,
    val treesByPath: Map<String, String> = emptyMap(),
    val fileContentsByPath: Map<String, String> = emptyMap(),
    val busyPaths: Set<String> = emptySet(),
    val error: String? = null,
)

/**
 * Every server's file browsing caches, side by side. Two servers can have the
 * same path with different contents, so a cache is never shared between them.
 */
class FsStateHolder {
    val slices = PerServerState(FsState())

    fun stateOf(serverId: String?): FsState = slices.get(serverId)

    fun flowFor(serverId: String?): kotlinx.coroutines.flow.Flow<FsState> = slices.flowFor(serverId)

    fun patch(
        serverId: String,
        fn: (FsState) -> FsState,
    ) = slices.patch(serverId, fn)

    fun markBusy(
        serverId: String,
        path: String,
    ) {
        patch(serverId) { it.copy(busyPaths = it.busyPaths + path) }
    }

    fun clearBusy(
        serverId: String,
        path: String,
    ) {
        patch(serverId) { it.copy(busyPaths = it.busyPaths - path) }
    }

    fun invalidateFile(
        serverId: String,
        path: String,
    ) {
        patch(serverId) { it.copy(fileContentsByPath = it.fileContentsByPath - path) }
    }

    fun remove(serverId: String) = slices.remove(serverId)

    fun clear() = slices.clear()
}

data class UsageState(
    val reports: Map<String, UsageReport?> = emptyMap(),
    val loading: Boolean = false,
    val loadingByProvider: Map<String, Boolean> = emptyMap(),
    val error: String? = null,
    val lastFetchedAt: Long? = null,
    val stats: UsageStats? = null,
    val statsDays: Int = 30,
    val statsLoading: Boolean = false,
    val statsError: String? = null,
)

/** Every server's provider usage, side by side. */
class UsageStateHolder {
    val slices = PerServerState(UsageState())

    fun stateOf(serverId: String?): UsageState = slices.get(serverId)

    fun flowFor(serverId: String?): kotlinx.coroutines.flow.Flow<UsageState> = slices.flowFor(serverId)

    fun patch(
        serverId: String,
        fn: (UsageState) -> UsageState,
    ) = slices.patch(serverId, fn)

    fun set(
        serverId: String,
        v: UsageState,
    ) = slices.set(serverId, v)

    fun invalidate(
        serverId: String,
        providerId: String? = null,
    ) {
        patch(serverId) { s ->
            if (providerId !=
                null
            ) {
                s.copy(reports = s.reports - providerId, loadingByProvider = s.loadingByProvider + (providerId to false))
            } else {
                s.copy(reports = emptyMap(), loadingByProvider = emptyMap(), lastFetchedAt = null)
            }
        }
    }

    fun remove(serverId: String) = slices.remove(serverId)

    fun clear() = slices.clear()
}

data class McpState(
    val servers: List<McpServerEntry> = emptyList(),
    val loading: Boolean = false,
    val loaded: Boolean = false,
    val busyServerIds: Set<String> = emptySet(),
    val error: String? = null,
)

data class PromptsState(
    val prompts: List<console.v1.Prompt> = emptyList(),
    val loading: Boolean = false,
    val busyPromptIds: Set<String> = emptySet(),
    val toggles: com.console.mobile.ui.components.common.new.PendingToggle = com.console.mobile.ui.components.common.new.PendingToggle(),
    val error: String? = null,
)

/** Saved prompts belong to the server they were read from, like MCP servers. */
class PromptsStateHolder {
    val slices = PerServerState(PromptsState())

    fun stateOf(serverId: String?): PromptsState = slices.get(serverId)

    fun flowFor(serverId: String?): kotlinx.coroutines.flow.Flow<PromptsState> = slices.flowFor(serverId)

    fun patch(
        serverId: String,
        fn: (PromptsState) -> PromptsState,
    ) = slices.patch(serverId, fn)

    fun entry(
        serverId: String,
        id: String,
    ): console.v1.Prompt? = stateOf(serverId).prompts.firstOrNull { it.id == id }

    fun remove(serverId: String) = slices.remove(serverId)

    fun clear() = slices.clear()
}

/** Every server's MCP server list, side by side. */
class McpStateHolder {
    val slices = PerServerState(McpState())

    fun stateOf(serverId: String?): McpState = slices.get(serverId)

    fun flowFor(serverId: String?): kotlinx.coroutines.flow.Flow<McpState> = slices.flowFor(serverId)

    fun patch(
        serverId: String,
        fn: (McpState) -> McpState,
    ) = slices.patch(serverId, fn)

    fun entry(
        serverId: String,
        id: String,
    ): McpServerEntry? = stateOf(serverId).servers.firstOrNull { it.id == id }

    fun remove(serverId: String) = slices.remove(serverId)

    fun clear() = slices.clear()
}

enum class TerminalStatus { Spawning, Running, Exited, Error }

data class TerminalRecord(
    val id: String,
    val serverId: String,
    val projectId: String,
    val status: TerminalStatus,
    val pid: Int? = null,
    val shell: String? = null,
    val cwd: String? = null,
    val cols: Int = 80,
    val rows: Int = 24,
    val error: String? = null,
    val revision: Int = 0,
)

class TerminalStateHolder {
    private val _terminals = MutableStateFlow<Map<String, TerminalRecord>>(emptyMap())
    val terminals: StateFlow<Map<String, TerminalRecord>> = _terminals.asStateFlow()
    private val _buffers = MutableStateFlow<Map<String, String>>(emptyMap())
    val buffers: StateFlow<Map<String, String>> = _buffers.asStateFlow()

    // Terminal frames arrive on OkHttp's WebSocket reader thread, so every
    // mutation below must be atomic. A plain read-modify-write on `.value` can
    // read a stale map and CAS it back over a concurrent update from another
    // terminal's reader thread, silently dropping that chunk. `update` retries
    // the transform on contention instead.
    fun ensure(record: TerminalRecord) {
        _terminals.update { if (it.containsKey(record.id)) it else it + (record.id to record) }
    }

    fun set(
        id: String,
        record: TerminalRecord,
    ) {
        _terminals.update { it + (id to record) }
    }

    fun patch(
        id: String,
        fn: (TerminalRecord) -> TerminalRecord,
    ) {
        _terminals.update { m ->
            val cur = m[id] ?: return@update m
            m + (id to fn(cur).copy(revision = cur.revision + 1))
        }
    }

    companion object {
        const val MAX_TERMINAL_BUFFER_CHARS = 100_000
    }

    fun remove(id: String) {
        _terminals.update { it - id }
        _buffers.update { it - id }
    }

    fun appendOutput(
        id: String,
        data: String,
    ) {
        _buffers.update { map ->
            val current = map[id].orEmpty() + data
            val capped =
                if (current.length > MAX_TERMINAL_BUFFER_CHARS) {
                    current.takeLast(MAX_TERMINAL_BUFFER_CHARS)
                } else {
                    current
                }
            map + (id to capped)
        }
    }

    fun findLive(
        serverId: String,
        projectId: String,
        cwd: String?,
    ): String? {
        val cands =
            _terminals.value.values.filter {
                it.serverId == serverId &&
                    it.projectId == projectId &&
                    (it.status == TerminalStatus.Spawning || it.status == TerminalStatus.Running)
            }
        if (cwd != null) cands.firstOrNull { it.cwd == cwd }?.let { return it.id }
        return cands.firstOrNull()?.id
    }

    fun clear() {
        _terminals.update { emptyMap() }
        _buffers.update { emptyMap() }
    }
}

@Serializable
data class Environment(
    val id: String,
    val name: String,
    val url: String,
)

data class EnvironmentsState(
    val environments: List<Environment> = emptyList(),
    val probes: Map<String, Boolean> = emptyMap(),
)

class EnvironmentsStateHolder(
    initial: EnvironmentsState = EnvironmentsState(),
) {
    private val _state = MutableStateFlow(initial)
    val state: StateFlow<EnvironmentsState> = _state.asStateFlow()

    fun set(v: EnvironmentsState) {
        _state.value = v
    }

    fun patch(fn: (EnvironmentsState) -> EnvironmentsState) {
        _state.update(fn)
    }
}

data class IntegrationsState(
    val integrations: List<console.v1.IntegrationStatus> = emptyList(),
    val loading: Boolean = false,
    val loaded: Boolean = false,
    val error: String? = null,
)

/** Every server's integration rows, side by side. */
class IntegrationsStateHolder {
    val slices = PerServerState(IntegrationsState())

    fun stateOf(serverId: String?): IntegrationsState = slices.get(serverId)

    fun flowFor(serverId: String?): kotlinx.coroutines.flow.Flow<IntegrationsState> = slices.flowFor(serverId)

    fun patch(
        serverId: String,
        fn: (IntegrationsState) -> IntegrationsState,
    ) = slices.patch(serverId, fn)

    fun remove(serverId: String) = slices.remove(serverId)

    fun clear() = slices.clear()
}

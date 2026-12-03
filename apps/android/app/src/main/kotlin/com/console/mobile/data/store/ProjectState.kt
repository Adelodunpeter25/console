package com.console.mobile.data.store

import console.v1.ProjectInfo
import console.v1.SessionHeader
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update

data class ProjectState(
    val projects: List<ProjectInfo> = emptyList(),
    val loading: Boolean = false,
    val sessions: List<SessionHeader> = emptyList(),
    val sessionsLoading: Boolean = false,
    val deletedSessions: List<SessionHeader> = emptyList(),
    val deletedLoading: Boolean = false,
    val sessionsByEnv: Map<String, List<SessionHeader>> = emptyMap(),
    val projectsByEnv: Map<String, List<ProjectInfo>> = emptyMap(),
    val envFilter: String? = null,
    // Servers whose last list load failed, so a down server reads as down and not as empty.
    val envErrors: Set<String> = emptySet(),
    val projectFilter: String? = null,
    // Set when a load fails, so screens can tell "backend unreachable" apart from
    // "genuinely empty". Without this both rendered as the same empty state.
    val error: String? = null,
)

class ProjectStateHolder(initial: ProjectState = ProjectState()) {
    private val _state = MutableStateFlow(initial)
    val state: StateFlow<ProjectState> = _state.asStateFlow()

    fun setLoading(loading: Boolean) { _state.update { it.copy(loading = loading) } }
    fun setError(error: String?) { _state.update { it.copy(error = error) } }
    fun patchSessionsLoading(loading: Boolean) { _state.update { it.copy(sessionsLoading = loading) } }
    fun patchDeletedLoading(loading: Boolean) { _state.update { it.copy(deletedLoading = loading) } }

    fun setProjects(v: List<ProjectInfo>) {
        _state.update { it.copy(projects = v, loading = false, error = null) }
    }
    fun addProject(p: ProjectInfo) { _state.update { it.copy(projects = it.projects + p) } }
    fun removeProject(id: String) { _state.update { it.copy(projects = it.projects.filter { p -> p.id != id }) } }
    fun setSessions(v: List<SessionHeader>) {
        _state.update { it.copy(sessions = v, sessionsLoading = false, error = null) }
    }
    fun prependSession(s: SessionHeader) { _state.update { it.copy(sessions = listOf(s) + it.sessions) } }
    fun mergeSessions(incoming: List<SessionHeader>) {
        if (incoming.isEmpty()) return
        _state.update { current ->
            val existingIds = current.sessions.mapTo(HashSet()) { it.id }
            val fresh = incoming.filterNot { it.id in existingIds }
            if (fresh.isEmpty()) current else current.copy(sessions = current.sessions + fresh)
        }
    }
    fun patchSession(id: String, patch: SessionHeader) {
        _state.update { state ->
            state.copy(
                sessions = replaceHeader(state.sessions, id, patch),
                // A chat on another server lives in that server's cached list.
                sessionsByEnv = state.sessionsByEnv.mapValues { (_, list) -> replaceHeader(list, id, patch) },
            )
        }
    }

    /** The list with one chat's header replaced; the same list when it has no such chat. */
    private fun replaceHeader(list: List<SessionHeader>, id: String, patch: SessionHeader): List<SessionHeader> =
        if (list.none { it.id == id }) list else list.map { s -> if (s.id == id) patch else s }
    fun unsettleSession(id: String) {
        _state.update {
            it.copy(
                sessions = it.sessions.map { s ->
                    if (s.id == id && s.settled_at != null) s.copy(settled_at = null) else s
                }
            )
        }
    }
    fun updateSessionTitle(id: String, title: String) {
        _state.update {
            it.copy(
                sessions = it.sessions.map { s ->
                    if (s.id == id) s.copy(title = title) else s
                }
            )
        }
    }
    fun removeSession(id: String) { _state.update { it.copy(sessions = it.sessions.filter { s -> s.id != id }) } }
    fun setDeleted(v: List<SessionHeader>) {
        _state.update { it.copy(deletedSessions = v, deletedLoading = false, error = null) }
    }
    fun removeDeleted(id: String) { _state.update { it.copy(deletedSessions = it.deletedSessions.filter { s -> s.id != id }) } }
    fun setEnvSessions(envId: String, sessions: List<SessionHeader>) {
        _state.update { it.copy(sessionsByEnv = it.sessionsByEnv + (envId to sessions)) }
    }
    fun setEnvProjects(envId: String, projects: List<ProjectInfo>) {
        _state.update { it.copy(projectsByEnv = it.projectsByEnv + (envId to projects)) }
    }
    fun removeEnv(envId: String) {
        _state.update {
            it.copy(
                sessionsByEnv = it.sessionsByEnv - envId,
                projectsByEnv = it.projectsByEnv - envId,
                envErrors = it.envErrors - envId,
                envFilter = if (it.envFilter == envId) null else it.envFilter,
            )
        }
    }
    fun setEnvError(envId: String, failed: Boolean) {
        _state.update { it.copy(envErrors = if (failed) it.envErrors + envId else it.envErrors - envId) }
    }
    fun setEnvFilter(envId: String?) { _state.update { it.copy(envFilter = envId) } }
    fun setProjectFilter(projectId: String?) { _state.update { it.copy(projectFilter = projectId) } }
    /** Show a server's cached lists at once; the refresh that follows only updates them. */
    fun switchActiveServer(envId: String) {
        _state.update {
            it.copy(
                projects = it.projectsByEnv[envId].orEmpty(),
                sessions = it.sessionsByEnv[envId].orEmpty(),
                loading = false,
                sessionsLoading = false,
                deletedSessions = emptyList(),
                deletedLoading = false,
                error = null,
            )
        }
    }
    fun clearActiveServer() {
        _state.update {
            it.copy(
                projects = emptyList(),
                loading = false,
                sessions = emptyList(),
                sessionsLoading = false,
                deletedSessions = emptyList(),
                deletedLoading = false,
                error = null,
            )
        }
    }
    fun clear() { _state.update { ProjectState() } }
}

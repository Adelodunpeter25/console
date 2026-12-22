package com.console.mobile.data.store

import com.console.mobile.data.model.SessionStatus
import console.v1.FileChangeSummary
import console.v1.SessionFileChange
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

data class SessionViewState(
    val sessionModelId: String? = null,
    val sessionProvider: String? = null,
    val sessionCwd: String? = null,
    val approvalMode: String = "plan-mode",
    val thinkingLevel: String? = null,
    // Set when the chat lives in a worktree; null for a plain checkout.
    val worktreeBranch: String? = null,
    // Name of the private folder copy a box chat lives in.
    val boxName: String? = null,
    // The server's own project link. A worktree chat's cwd moves to the
    // worktree folder, outside the project's path, so path matching alone
    // loses the project; this id survives the move.
    val projectId: String? = null,
    // A new chat that will start in a fresh worktree once its first message creates the session.
    val worktreePending: Boolean = false,
    // A new chat that will get a private copy of the project folder on creation.
    val boxPending: Boolean = false,
    // Branch the pending worktree is cut from; null lets the server use the repo default.
    val worktreeBase: String? = null,
    // A new chat where "No project" was picked on purpose, so it reads as that
    // instead of as a chat that has no folder yet.
    val projectCleared: Boolean = false,
    // The server a new chat will be created on, chosen in the composer's dropdown.
    // Null for a chat that already lives on a server (its server is where it is listed).
    val serverId: String? = null,
    // Why a pending worktree launch failed, from the chat's detail header; the
    // lightweight list rows carry only launch_state.
    val launchError: String? = null,
)

val EMPTY_SESSION_VIEW = SessionViewState()

class SessionStateHolder {
    private val _statuses = MutableStateFlow<Map<String, SessionStatus>>(emptyMap())
    val statuses: StateFlow<Map<String, SessionStatus>> = _statuses.asStateFlow()

    private val _views = MutableStateFlow<Map<String, SessionViewState>>(emptyMap())
    val views: StateFlow<Map<String, SessionViewState>> = _views.asStateFlow()

    private val _sessionChanges = MutableStateFlow<Map<String, List<SessionFileChange>>>(emptyMap())
    val sessionChanges: StateFlow<Map<String, List<SessionFileChange>>> = _sessionChanges.asStateFlow()

    private val _changeSummaries = MutableStateFlow<Map<String, FileChangeSummary>>(emptyMap())
    val changeSummaries: StateFlow<Map<String, FileChangeSummary>> = _changeSummaries.asStateFlow()

    /**
     * What each chat's Changes view is showing: null for the working tree, a
     * sha for a commit. Held here, not in the screen, so leaving the Changes
     * tab and coming back lands on the same selection — and so the composer
     * pill and the screen can never disagree about which one it is.
     */
    private val _changesSelection = MutableStateFlow<Map<String, String?>>(emptyMap())
    val changesSelection: StateFlow<Map<String, String?>> = _changesSelection.asStateFlow()

    fun setStatusesSeed(ids: Map<String, SessionStatus>) {
        val cur = _statuses.value.toMutableMap()
        for ((id, s) in ids) cur.putIfAbsent(id, s)
        _statuses.value = cur
    }

    /** Set many chats' statuses with one update, instead of one map copy per chat. */
    fun setStatuses(updates: Map<String, SessionStatus>) {
        if (updates.isEmpty()) return
        _statuses.value = _statuses.value + updates
    }

    fun setStatus(
        id: String,
        status: SessionStatus,
    ) {
        _statuses.value = _statuses.value + (id to status)
    }

    fun clearStatus(id: String) {
        _statuses.value = _statuses.value - id
    }

    fun clearAll() {
        _statuses.value = emptyMap()
        _views.value = emptyMap()
        _sessionChanges.value = emptyMap()
        _changeSummaries.value =
            emptyMap()
        _changesSelection.value = emptyMap()
    }

    /** Forget everything held for one chat, when its server goes away. */
    fun remove(id: String) {
        _statuses.value = _statuses.value - id
        _views.value = _views.value - id
        _sessionChanges.value = _sessionChanges.value - id
        _changeSummaries.value = _changeSummaries.value - id
        _changesSelection.value = _changesSelection.value - id
    }

    /** Select a commit for a chat's Changes view, or null for the working tree. */
    fun setChangesSelection(
        id: String,
        sha: String?,
    ) {
        _changesSelection.value = _changesSelection.value + (id to sha)
    }

    /**
     * New chats pick a project from the active server, so their picks mean
     * nothing on another server. The composer text is kept elsewhere.
     */
    fun removeNewChatViews() {
        _views.value =
            _views.value.filterKeys {
                !com.console.mobile.core.chat
                    .isNewChatId(it)
            }
    }

    fun setSessionChanges(
        id: String,
        changes: List<SessionFileChange>,
    ) {
        _sessionChanges.value = _sessionChanges.value + (id to changes)
    }

    fun setChangeSummary(
        id: String,
        summary: FileChangeSummary?,
    ) {
        _changeSummaries.value =
            if (summary == null) {
                _changeSummaries.value - id
            } else {
                _changeSummaries.value + (id to summary)
            }
    }

    fun patchReviewed(
        id: String,
        path: String,
        turnIndex: Int,
        reviewed: Boolean,
    ) {
        val cur = _sessionChanges.value.toMutableMap()
        cur[id] =
            (cur[id] ?: emptyList()).map { c ->
                if (c.path == path && c.turn_index == turnIndex) c.copy(reviewed = reviewed) else c
            }
        _sessionChanges.value = cur
    }

    fun getView(id: String): SessionViewState = _views.value[id] ?: EMPTY_SESSION_VIEW

    fun setView(
        id: String,
        view: SessionViewState,
    ) {
        _views.value = _views.value + (id to view)
    }

    fun updateApprovalMode(
        id: String,
        mode: String,
    ) {
        val cur = _views.value[id] ?: EMPTY_SESSION_VIEW
        _views.value = _views.value + (id to cur.copy(approvalMode = mode))
    }

    fun removeView(id: String) {
        _views.value = _views.value - id
    }

    fun applyHeader(
        id: String,
        modelId: String?,
        provider: String?,
        cwd: String?,
        approvalMode: String?,
        status: SessionStatus?,
    ) {
        setView(id, SessionViewState(modelId, provider, cwd, approvalMode ?: "plan-mode"))
        if (status != null) setStatus(id, status)
    }
}

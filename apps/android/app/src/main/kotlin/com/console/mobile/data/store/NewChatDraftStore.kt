package com.console.mobile.data.store

import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

/**
 * The one new chat's picks, held in memory. The slot id (`new-chat:draft`)
 * already means there is at most one new chat at a time, so a single owned
 * store fits: leaving a new chat wipes nothing, and these picks — not a
 * per-chat view — are what the next new chat opens with. Across app restarts
 * and devices the server's floating draft is what restores them; the app does
 * nothing without a server anyway, so nothing is cached locally.
 */
data class NewChatPicks(
    val serverId: String? = null,
    val projectId: String? = null,
    val projectCwd: String? = null,
    // "No project" was picked on purpose, so it reads as that instead of as a
    // chat that has no folder yet.
    val projectCleared: Boolean = false,
    val sessionProvider: String? = null,
    val sessionModelId: String? = null,
    val thinkingLevel: String? = null,
    val approvalMode: String = "plan-mode",
    val worktreePending: Boolean = false,
    val worktreeBase: String? = null,
    val worktreeBranch: String? = null,
)

class NewChatDraftStore(
    initial: NewChatPicks? = null,
) {
    private val _picks = MutableStateFlow(initial)
    val picks: StateFlow<NewChatPicks?> = _picks.asStateFlow()

    val current: NewChatPicks? get() = _picks.value

    fun set(picks: NewChatPicks) {
        _picks.value = picks
    }

    fun update(fn: (NewChatPicks) -> NewChatPicks) {
        set(fn(_picks.value ?: NewChatPicks()))
    }

    /** A commit consumed the new chat: the next one starts fresh. */
    fun clear() {
        _picks.value = null
    }
}

fun SessionViewState.toNewChatPicks() =
    NewChatPicks(
        serverId = serverId,
        projectId = projectId,
        projectCwd = sessionCwd,
        projectCleared = projectCleared,
        sessionProvider = sessionProvider,
        sessionModelId = sessionModelId,
        thinkingLevel = thinkingLevel,
        approvalMode = approvalMode,
        worktreePending = worktreePending,
        worktreeBase = worktreeBase,
        worktreeBranch = worktreeBranch,
    )

fun NewChatPicks.toSessionView() =
    SessionViewState(
        sessionModelId = sessionModelId,
        sessionProvider = sessionProvider,
        sessionCwd = projectCwd,
        approvalMode = approvalMode,
        thinkingLevel = thinkingLevel,
        projectId = projectId,
        worktreePending = worktreePending,
        worktreeBase = worktreeBase,
        worktreeBranch = worktreeBranch,
        projectCleared = projectCleared,
        serverId = serverId,
    )

/** Mirror a new chat's picks into the store, so the next new chat opens with them. */
fun NewChatDraftStore.saveFromView(view: SessionViewState) {
    set(view.toNewChatPicks())
}

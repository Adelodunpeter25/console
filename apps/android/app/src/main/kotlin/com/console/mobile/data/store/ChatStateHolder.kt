package com.console.mobile.data.store

import com.console.mobile.core.chat.ChatSessionState
import com.console.mobile.core.chat.createChatSessionState
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update

class ChatStateHolder(
    initial: Map<String, ChatSessionState> = emptyMap(),
) {
    private val _sessions = MutableStateFlow(initial)
    val sessions: StateFlow<Map<String, ChatSessionState>> = _sessions.asStateFlow()

    private val _agentBrowserTabsTick = MutableStateFlow(0)

    /** Bumped by the server's browser_tabs push; the chat screen refetches. */
    val agentBrowserTabsTick: StateFlow<Int> = _agentBrowserTabsTick.asStateFlow()

    fun bumpAgentBrowserTabs() {
        _agentBrowserTabsTick.value += 1
    }

    fun get(id: String): ChatSessionState = _sessions.value[id] ?: createChatSessionState()

    fun update(
        id: String,
        fn: (ChatSessionState) -> ChatSessionState,
    ) {
        _sessions.update { map ->
            val cur = map[id] ?: createChatSessionState()
            map + (id to fn(cur))
        }
    }

    fun setAll(all: Map<String, ChatSessionState>) {
        _sessions.value = all
    }

    fun setInput(
        id: String,
        value: String,
    ) = update(id) { it.copy(input = value) }

    fun clear(id: String) {
        _sessions.update { it + (id to createChatSessionState()) }
    }

    /** Drop a session's local state entirely (not reset to empty), so a draft can't outlive it. */
    fun remove(id: String) {
        _sessions.update { it - id }
    }

    fun clearAll() {
        _sessions.update { emptyMap() }
    }
}

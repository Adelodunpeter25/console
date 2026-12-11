package com.console.mobile.ui.components.common.new

import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.console.mobile.AppContainer

/** The server a chat-scoped screen acts on, and its name for the header. */
class ChatServer(
    val serverId: String?,
    val name: String?,
)

/**
 * Computer, Devices and Ports are only opened from a chat, so they act on that
 * chat's server. There is nothing to choose; with no chat selected there is no
 * server, and the screen says so rather than guessing one.
 */
@Composable
fun rememberChatServer(): ChatServer {
    val appState by AppContainer.appStateHolder.state.collectAsStateWithLifecycle()
    val environments by AppContainer.environmentsStateHolder.state.collectAsStateWithLifecycle()
    val chatId = appState.selectedSessionId
    val serverId = chatId?.let { AppContainer.chatServerRouter.serverIdFor(it) }
    return ChatServer(serverId = serverId, name = environments.environments.firstOrNull { it.id == serverId }?.name)
}

package com.console.mobile.data.model

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

/** A chat's move to another of the account's servers, as the server it is on reports it. */
@Serializable
data class ChatMove(
    val serverId: String = "",
    val serverName: String = "",
    val state: String = "",
    val sentBytes: Long = 0,
    /** 0 while it is not known. */
    val totalBytes: Long = 0,
    /** Set while finishing when the other server does not answer. */
    val waiting: String = "",
    val error: String = "",
    val code: String = "",
    /** What would be sent, when [code] is "large". */
    val size: Long = 0,
) {
    val failed get() = state == "failed"
    val done get() = state == "moved"

    /** A state this version does not know counts as under way. */
    val running get() = !failed && !done && state != "cancelled"
}

/** Where a chat went; kept on the old one. */
@Serializable
data class MovedChat(
    /** The old chat. */
    val sessionId: String = "",
    val serverId: String = "",
    val serverName: String = "",
    /** The new chat, on that server. */
    val chatId: String = "",
    /** The move is still finishing. */
    val pending: Boolean = false,
    /** What could not go along, such as "1 webhook". */
    val left: List<String> = emptyList(),
)

@Serializable
data class MoveServer(
    val id: String = "",
    val name: String = "",
    val allows: Boolean = false,
    val online: Boolean = false,
)

@Serializable
data class ChatMoveStatus(
    val canMove: Boolean = false,
    val reason: String = "",
    val servers: List<MoveServer> = emptyList(),
    @SerialName("move") val current: ChatMove? = null,
    val moved: MovedChat? = null,
)

@Serializable
data class MoveModel(
    val id: String = "",
    val provider: String = "",
)

@Serializable
data class MoveProvider(
    val name: String = "",
    val displayName: String = "",
    val models: List<MoveModel> = emptyList(),
)

@Serializable
data class ChatMoveOptions(
    val modelAvailable: Boolean = false,
    val providers: List<MoveProvider> = emptyList(),
)

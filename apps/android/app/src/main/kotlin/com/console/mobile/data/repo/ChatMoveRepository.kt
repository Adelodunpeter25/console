package com.console.mobile.data.repo

import com.console.mobile.data.api.ApiException
import com.console.mobile.data.api.ConsoleApi
import com.console.mobile.data.model.ChatMove
import com.console.mobile.data.model.ChatMoveStatus
import com.console.mobile.data.model.MoveModel
import com.console.mobile.data.model.MoveProvider
import com.console.mobile.data.model.MoveServer
import com.console.mobile.data.model.MovedChat
import com.console.mobile.data.store.AppStateHolder
import com.console.mobile.data.store.MobileTab
import com.console.mobile.ui.components.ConfirmButton
import com.console.mobile.ui.components.confirmAlert
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.async
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

/** What the move sheet shows. */
sealed interface MoveStep {
    /** Waiting for an answer; the text says for what. */
    data class Busy(
        val text: String,
    ) : MoveStep

    /** There is nothing to choose; the text says why. */
    data class Notice(
        val text: String,
    ) : MoveStep

    data class Pick(
        val servers: List<MoveServer>,
        /** Why the chat cannot move right now, or "". */
        val blocked: String,
    ) : MoveStep

    /** The new server lacks the chat's model. */
    data class Model(
        val server: MoveServer,
        val providers: List<MoveProvider>,
    ) : MoveStep

    /** The move is big enough to ask first. */
    data class Large(
        val server: MoveServer,
        val size: Long,
    ) : MoveStep

    /** Under way; the numbers are in [ChatMovesState.running]. */
    data object Running : MoveStep

    data class Done(
        val moved: MovedChat,
    ) : MoveStep
}

data class MoveSheetState(
    val chatId: String,
    val step: MoveStep,
    val error: String? = null,
    /** The model picked for the new server, kept for a move that asks again. */
    val model: MoveModel? = null,
    /** The other server went silent at the very end, so cancelling cannot tell where the chat is active. */
    val undecided: Boolean = false,
    /** Only the reply to the newest request may change the sheet. */
    val ticket: Int = 0,
)

data class ChatMovesState(
    /** Saved servers whose chats can move. */
    val servers: Set<String> = emptySet(),
    /** Old chats that moved, by the saved server they were on and their id. */
    val moved: Map<String, Map<String, MovedChat>> = emptyMap(),
    /** Moves under way, by chat. */
    val running: Map<String, ChatMove> = emptyMap(),
    val sheet: MoveSheetState? = null,
) {
    fun movedFrom(
        serverId: String?,
        chatId: String,
    ): MovedChat? = moved[serverId]?.get(chatId)

    fun canOffer(
        serverId: String?,
        chatId: String,
    ): Boolean = serverId in servers && movedFrom(serverId, chatId) == null
}

private const val POLL_MS = 1_000L

/**
 * Moving a chat to another server: the sheet that starts it, following a move
 * until it is done, and what is known about chats that moved. The server the
 * chat is on does the work, so closing the sheet or the app does not stop it.
 *
 * Main thread only.
 */
class ChatMoveRepository(
    private val servers: SettingsServers,
    private val router: ChatServerRouter,
    private val sessions: SessionRepository,
    private val appState: AppStateHolder,
    /** The saved connection for one of the account's servers, by its account id. */
    private val connectionFor: suspend (String) -> String?,
    /** Brings a chat on screen from wherever the app is. */
    private val openChat: (String) -> Unit,
    private val scope: CoroutineScope,
) {
    private val _state = MutableStateFlow(ChatMovesState())
    val state: StateFlow<ChatMovesState> = _state.asStateFlow()

    /** Chats a loop is following. It ends by itself once the move does. */
    private val watched = mutableSetOf<String>()

    /** Chats on screen being replaced by the one they became. */
    private val replacing = mutableSetOf<String>()

    /** Chats being asked about because another device may be moving them. */
    private val asking = mutableSetOf<String>()
    private var lastTicket = 0

    private suspend fun <T> attempt(send: suspend () -> T): Result<T> =
        try {
            Result.success(send())
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            Result.failure(e)
        }

    private fun Throwable.text() = message ?: "Could not reach the server."

    private fun Throwable.reason() = (this as? ApiException)?.reason

    private fun apiFor(chatId: String): ConsoleApi = router.serverIdFor(chatId)?.let(servers::api) ?: throw ApiException("This chat's server is not connected.")

    private fun isOnScreen(chatId: String) = appState.state.value.let { it.selectedSessionId == chatId && it.activeTab != MobileTab.Home }

    private fun storeMoved(
        serverId: String,
        list: List<MovedChat>,
    ) = _state.update { it.copy(moved = it.moved + (serverId to list.associateBy(MovedChat::sessionId))) }

    private fun stopFollowing(chatId: String) = _state.update { it.copy(running = it.running - chatId) }

    /** Ask a server whether its chats can move, and which already did. */
    fun refresh(serverId: String) {
        val api = servers.api(serverId) ?: return
        scope.launch {
            val asked = async { attempt { api.remoteAccess() } }
            val moved = attempt { api.movedChats() }.getOrElse { return@launch }
            storeMoved(serverId, moved.orEmpty())
            val feature = asked.await().getOrElse { return@launch }
            _state.update {
                it.copy(servers = if (feature != null && moved != null) it.servers + serverId else it.servers - serverId)
            }
        }
    }

    // ── The sheet ──────────────────────────────────────────────────────────

    private fun editSheet(
        chatId: String,
        edit: (MoveSheetState) -> MoveSheetState?,
    ) = _state.update { state ->
        state.sheet?.takeIf { it.chatId == chatId }?.let { state.copy(sheet = edit(it)) } ?: state
    }

    /** Show a step that waits for a request, and return the request's ticket. */
    private fun wait(
        chatId: String,
        text: String,
    ): Int {
        val ticket = ++lastTicket
        editSheet(chatId) { it.copy(step = MoveStep.Busy(text), error = null, ticket = ticket) }
        return ticket
    }

    private fun isNewest(ticket: Int) = _state.value.sheet?.ticket == ticket

    fun openSheet(chatId: String) {
        _state.update { it.copy(sheet = MoveSheetState(chatId, MoveStep.Running)) }
        if (chatId !in _state.value.running) read(chatId)
    }

    /** Closing the sheet leaves a move that has started running. */
    fun closeSheet() = _state.update { it.copy(sheet = null) }

    /** Ask where the chat stands and show that, with what went wrong just before, if anything did. */
    private fun read(
        chatId: String,
        error: String? = null,
    ) {
        val ticket = wait(chatId, "Looking for your servers…")
        scope.launch {
            val answer = attempt { apiFor(chatId).chatMove(chatId) }
            if (isNewest(ticket)) show(chatId, answer, error)
        }
    }

    private fun show(
        chatId: String,
        answer: Result<ChatMoveStatus?>,
        error: String? = null,
    ) {
        val failed = answer.exceptionOrNull()
        val status = answer.getOrNull()
        val current = status?.current
        val moved = status?.moved?.takeUnless { it.pending }
        var shownError = error
        val step =
            when {
                failed != null -> {
                    shownError = null
                    MoveStep.Notice(error ?: failed.text())
                }

                status == null -> {
                    MoveStep.Notice("Update this chat's server to move its chats.")
                }

                moved != null -> {
                    MoveStep.Done(moved)
                }

                current != null && current.running -> {
                    follow(chatId, current)
                    MoveStep.Running
                }

                current != null && current.failed && current.code == "large" -> {
                    MoveStep.Large(
                        status.servers.firstOrNull { it.id == current.serverId }
                            ?: MoveServer(current.serverId, current.serverName, allows = true, online = true),
                        current.size,
                    )
                }

                else -> {
                    shownError = error ?: current?.error?.takeIf { it.isNotEmpty() }
                    MoveStep.Pick(status.servers, if (status.canMove) "" else status.reason)
                }
            }
        editSheet(chatId) { it.copy(step = step, error = shownError) }
    }

    /** The user picked a server: move there, or ask for a model first. */
    fun pickServer(
        server: MoveServer,
        askModel: Boolean = false,
    ) {
        val chatId = _state.value.sheet?.chatId ?: return
        val ticket = wait(chatId, "Checking ${server.name}…")
        scope.launch {
            val answer = attempt { apiFor(chatId).chatMoveOptions(chatId, server.id) }
            if (!isNewest(ticket)) return@launch
            val options = answer.getOrElse { return@launch read(chatId, it.text()) }
            if (options.modelAvailable && !askModel) {
                editSheet(chatId) { it.copy(model = null) }
                start(server)
            } else {
                editSheet(chatId) { it.copy(step = MoveStep.Model(server, options.providers.filter { p -> p.models.isNotEmpty() })) }
            }
        }
    }

    /** [model] is null to keep what was picked before, if anything was. */
    fun start(
        server: MoveServer,
        model: MoveModel? = null,
        confirmLarge: Boolean = false,
    ) {
        val sheet = _state.value.sheet ?: return
        val chatId = sheet.chatId
        val picked = model ?: sheet.model
        editSheet(chatId) { it.copy(model = picked) }
        val ticket = wait(chatId, "Starting…")
        scope.launch {
            attempt { apiFor(chatId).startChatMove(chatId, server.id, picked, confirmLarge) }
                .onSuccess { started ->
                    // Followed even when the sheet was closed meanwhile.
                    follow(chatId, started)
                    editSheet(chatId) { it.copy(step = MoveStep.Running) }
                }.onFailure {
                    when {
                        !isNewest(ticket) -> Unit

                        it.reason() == "model" -> pickServer(server, askModel = true)

                        // A lost reply looks the same as a refusal here, so ask whether it is moving.
                        else -> read(chatId, it.text())
                    }
                }
        }
    }

    fun cancel() {
        val chatId = _state.value.sheet?.chatId ?: return
        scope.launch {
            attempt { apiFor(chatId).cancelChatMove(chatId) }
                .onSuccess { ended ->
                    // It had already happened: the loop following it says so.
                    if (ended?.done == true) return@launch
                    stopFollowing(chatId)
                    editSheet(chatId) { null }
                }.onFailure { error ->
                    editSheet(chatId) { it.copy(undecided = error.reason() == "offline", error = error.text()) }
                }
        }
    }

    // ── Following a move ───────────────────────────────────────────────────

    private fun follow(
        chatId: String,
        current: ChatMove,
    ) {
        _state.update { it.copy(running = it.running + (chatId to current)) }
        if (!watched.add(chatId)) return
        // Kept from the start: the chat leaves the lists when it is deleted.
        val serverId = router.serverIdFor(chatId)
        scope.launch {
            try {
                do {
                    delay(POLL_MS)
                    val answer = attempt { serverId?.let(servers::api)?.chatMove(chatId) }
                } while (stillRunning(serverId, chatId, answer))
            } finally {
                watched.remove(chatId)
            }
        }
    }

    private fun stillRunning(
        serverId: String?,
        chatId: String,
        answer: Result<ChatMoveStatus?>,
    ): Boolean {
        // Cancelled here while the request was out.
        if (chatId !in _state.value.running) return false
        // The move does not need this app, so just look again.
        val status = answer.getOrElse { return true }
        val current = status?.current
        val moved = status?.moved?.takeUnless { it.pending }
        if (serverId != null && moved != null) {
            finish(serverId, moved)
            return false
        }
        if (current != null && (current.running || current.done)) {
            _state.update { it.copy(running = it.running + (chatId to current)) }
            return true
        }
        stopFollowing(chatId)
        when {
            status == null -> editSheet(chatId) { null }
            _state.value.sheet?.chatId == chatId -> show(chatId, answer)
            current?.failed == true -> confirmAlert("Chat not moved", "This chat was not moved to ${current.serverName}: ${current.error}")
        }
        return false
    }

    private fun finish(
        serverId: String,
        moved: MovedChat,
    ) {
        val chatId = moved.sessionId
        stopFollowing(chatId)
        _state.update { it.copy(moved = it.moved + (serverId to (it.moved[serverId].orEmpty() + (chatId to moved)))) }
        val onScreen = isOnScreen(chatId)
        editSheet(chatId) { if (onScreen && moved.left.isEmpty()) null else it.copy(step = MoveStep.Done(moved), error = null) }
        if (onScreen) {
            replacing.add(chatId)
            load(moved, replaces = true)
        }
    }

    /**
     * A chat was deleted on its server. When it is on screen it may have moved
     * instead: true means that this finds out, and shows the chat it became or
     * drops it.
     */
    fun takeOverDeleted(chatId: String): Boolean {
        if (chatId in replacing) return true
        val serverId = router.serverIdFor(chatId) ?: return false
        val api = servers.api(serverId)
        if (api == null || serverId !in _state.value.servers || !isOnScreen(chatId)) return false
        replacing.add(chatId)
        scope.launch {
            attempt { api.movedChats() }.onSuccess { storeMoved(serverId, it.orEmpty()) }
            stopFollowing(chatId)
            val moved = _state.value.movedFrom(serverId, chatId)?.takeUnless { it.pending }
            if (moved != null) {
                load(moved, replaces = true)
            } else {
                replacing.remove(chatId)
                sessions.dropDeleted(chatId)
            }
        }
        return true
    }

    /** The user asked for the chat an old one became. */
    fun open(moved: MovedChat) {
        closeSheet()
        load(moved, replaces = false)
    }

    private fun load(
        moved: MovedChat,
        replaces: Boolean,
    ) {
        scope.launch {
            val answer =
                attempt {
                    val connection =
                        connectionFor(moved.serverId)
                            ?: throw ApiException("This app is not connected to ${moved.serverName}. Open Settings > Account to check it.")
                    sessions.adoptChat(connection, moved.chatId)
                }
            answer
                .onSuccess {
                    when {
                        !replaces -> openChat(moved.chatId)
                        isOnScreen(moved.sessionId) -> appState.setSelectedSessionId(moved.chatId)
                    }
                }.onFailure { confirmAlert("This chat moved to ${moved.serverName}", it.text()) }
            if (replaces) {
                replacing.remove(moved.sessionId)
                sessions.dropDeleted(moved.sessionId)
            }
        }
    }

    /** Something about a chat changed: when it is on screen, another device may be moving it. */
    fun check(
        serverId: String,
        chatId: String,
        working: Boolean,
    ) {
        if (working || serverId !in _state.value.servers || chatId in _state.value.running || !isOnScreen(chatId)) return
        val api = servers.api(serverId) ?: return
        if (!asking.add(chatId)) return
        scope.launch {
            val answer = attempt { api.chatMove(chatId) }
            asking.remove(chatId)
            answer
                .getOrNull()
                ?.current
                ?.takeIf { it.running }
                ?.let { follow(chatId, it) }
        }
    }

    // ── Using an old chat again ────────────────────────────────────────────

    /**
     * Unlock an old chat. The server first makes sure that the new one is gone;
     * when it cannot, the user decides.
     */
    fun unlock(
        chatId: String,
        force: Boolean = false,
    ) {
        val serverId = router.serverIdFor(chatId) ?: return
        val state = _state.value
        val name = state.running[chatId]?.serverName ?: state.movedFrom(serverId, chatId)?.serverName ?: "the other server"
        scope.launch {
            attempt { apiFor(chatId).unlockMovedChat(chatId, force) }
                .onSuccess {
                    stopFollowing(chatId)
                    _state.update { it.copy(moved = it.moved + (serverId to (it.moved[serverId].orEmpty() - chatId))) }
                    editSheet(chatId) { null }
                }.onFailure { error ->
                    if (error.reason() == "offline" && !force) {
                        confirmAlert(
                            "$name does not answer",
                            "If the chat still exists on $name, you will have two copies that go separate ways.",
                            listOf(
                                ConfirmButton("Cancel", cancel = true),
                                ConfirmButton("Use it here", destructive = true, onPress = { unlock(chatId, force = true) }),
                            ),
                        )
                    } else {
                        confirmAlert("Can't use this chat here", error.text())
                    }
                }
        }
    }
}

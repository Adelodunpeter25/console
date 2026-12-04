package com.console.mobile

import com.console.mobile.core.chat.ChatSessionState
import com.console.mobile.data.store.ChatStateHolder
import com.console.mobile.data.store.ProjectState
import com.console.mobile.data.store.ProjectStateHolder
import com.console.mobile.data.store.SessionStateHolder
import com.console.mobile.data.store.SessionViewState
import console.v1.ProjectInfo
import console.v1.SessionListItem
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** Every server's lists sit side by side; nothing is swapped in or out. */
class ServerSwitchStateTest {
    private fun chat(id: String) = SessionListItem(id = id)

    @Test
    fun eachServerKeepsItsOwnList() {
        val holder = ProjectStateHolder()
        holder.setServerSessions("a", listOf(chat("a1")))
        holder.setServerSessions("b", listOf(chat("b1"), chat("b2")))
        assertEquals(listOf("a1"), holder.state.value.sessionsOf("a").map { it.id })
        assertEquals(listOf("b1", "b2"), holder.state.value.sessionsOf("b").map { it.id })
    }

    @Test
    fun reloadingOneServerLeavesTheOthersAlone() {
        val holder = ProjectStateHolder()
        holder.setServerSessions("a", listOf(chat("a1")))
        holder.setServerSessions("b", listOf(chat("b1")))
        holder.setServerSessions("b", listOf(chat("b1"), chat("b9")))
        assertEquals(listOf("a1"), holder.state.value.sessionsOf("a").map { it.id })
    }

    @Test
    fun removingAServerDropsOnlyItsSlice() {
        val holder = ProjectStateHolder()
        holder.setServerSessions("a", listOf(chat("a1")))
        holder.setServerProjects("a", listOf(ProjectInfo(id = "pa", name = "A")))
        holder.setServerSessions("b", listOf(chat("b1")))
        holder.setServerError("a", "down")
        holder.removeServer("a")
        assertEquals(setOf("b"), holder.state.value.sessionsByServer.keys)
        assertTrue(holder.state.value.projectsByServer.isEmpty())
        assertTrue(holder.state.value.errorsByServer.isEmpty())
    }

    @Test
    fun aServerWithNothingLoadedYetHasEmptyLists() {
        val state = ProjectState()
        assertTrue(state.sessionsOf("new").isEmpty())
        assertTrue(state.projectsOf("new").isEmpty())
    }

    @Test
    fun draftsAndTranscriptsAreNotTouchedByLoadingAServer() {
        val chats = ChatStateHolder(mapOf("a1" to ChatSessionState(input = "half-written")))
        val holder = ProjectStateHolder()
        holder.setServerSessions("b", listOf(chat("b1")))
        assertEquals("half-written", chats.get("a1").input)
    }

    @Test
    fun forgettingOneChatLeavesOthersAlone() {
        val views = SessionStateHolder()
        views.setView("keep", SessionViewState(projectId = "p"))
        views.setView("drop", SessionViewState(projectId = "q"))
        views.remove("drop")
        assertEquals(setOf("keep"), views.views.value.keys)
    }

    @Test
    fun newChatPicksAreDroppedButSentChatsKeepTheirs() {
        val views = SessionStateHolder()
        views.setView("new-chat:draft", SessionViewState(projectId = "p"))
        views.setView("c1", SessionViewState(projectId = "p"))
        views.removeNewChatViews()
        assertEquals(setOf("c1"), views.views.value.keys)
    }
}
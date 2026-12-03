package com.console.mobile

import com.console.mobile.core.chat.ChatSessionState
import com.console.mobile.data.store.ChatStateHolder
import com.console.mobile.data.store.ProjectState
import com.console.mobile.data.store.ProjectStateHolder
import com.console.mobile.data.store.SessionStateHolder
import com.console.mobile.data.store.SessionViewState
import console.v1.ProjectInfo
import console.v1.SessionHeader
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** What stays and what goes when the default server changes. */
class ServerSwitchStateTest {
    private fun chat(id: String) = SessionHeader(id = id)

    @Test
    fun switchingShowsTheNewServersCachedListsAtOnce() {
        val holder = ProjectStateHolder(
            ProjectState(
                sessions = listOf(chat("a1")),
                sessionsByEnv = mapOf("a" to listOf(chat("a1")), "b" to listOf(chat("b1"), chat("b2"))),
                projectsByEnv = mapOf("b" to listOf(ProjectInfo(id = "pb", name = "B"))),
            ),
        )
        holder.switchActiveServer("b")
        assertEquals(listOf("b1", "b2"), holder.state.value.sessions.map { it.id })
        assertEquals(listOf("pb"), holder.state.value.projects.map { it.id })
    }

    @Test
    fun switchingKeepsEveryServersCache() {
        val holder = ProjectStateHolder(
            ProjectState(sessionsByEnv = mapOf("a" to listOf(chat("a1")), "b" to listOf(chat("b1")))),
        )
        holder.switchActiveServer("b")
        assertEquals(setOf("a", "b"), holder.state.value.sessionsByEnv.keys)
    }

    @Test
    fun aServerWithNoCacheShowsAnEmptyListUntilItLoads() {
        val holder = ProjectStateHolder(ProjectState(sessions = listOf(chat("a1"))))
        holder.switchActiveServer("new")
        assertTrue(holder.state.value.sessions.isEmpty())
    }

    @Test
    fun draftsAndTranscriptsInChatsAreNotTouchedByAServerSwitch() {
        val chats = ChatStateHolder(mapOf("a1" to ChatSessionState(input = "half-written")))
        val holder = ProjectStateHolder(ProjectState(sessionsByEnv = mapOf("b" to listOf(chat("b1")))))
        holder.switchActiveServer("b")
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

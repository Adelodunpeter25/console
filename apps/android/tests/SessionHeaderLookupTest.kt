package com.console.mobile

import com.console.mobile.data.repo.findSessionHeader
import com.console.mobile.data.store.ProjectStateHolder
import console.v1.SessionListItem
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Test

/** A chat on any server has a title, because the lookup reads every server's list. */
class SessionListItemLookupTest {
    private fun chat(id: String, title: String) = SessionListItem(id = id, title = title)

    @Test
    fun aChatIsFoundOnWhicheverServerListsIt() {
        val lists = mapOf("a" to listOf(chat("a1", "First")), "b" to listOf(chat("b1", "Second")))
        assertEquals("First", findSessionHeader("a1", lists)?.title)
        assertEquals("Second", findSessionHeader("b1", lists)?.title)
    }

    @Test
    fun anUnknownChatHasNoHeader() {
        assertNull(findSessionHeader("zz", mapOf("a" to listOf(chat("a1", "x")))))
    }

    @Test
    fun patchingAChatUpdatesTheServerThatListsIt() {
        val holder = ProjectStateHolder()
        holder.setServerSessions("a", listOf(chat("a1", "A")))
        holder.setServerSessions("b", listOf(chat("b1", "Old")))
        holder.patchSession("b1", chat("b1", "Renamed"))
        assertEquals("Renamed", holder.state.value.sessionsOf("b").single().title)
        assertEquals("A", holder.state.value.sessionsOf("a").single().title)
    }

    @Test
    fun patchingLeavesListsWithoutThatChatUntouched() {
        val a = listOf(chat("a1", "A"))
        val holder = ProjectStateHolder()
        holder.setServerSessions("a", a)
        holder.setServerSessions("b", listOf(chat("b1", "B")))
        holder.patchSession("b1", chat("b1", "B2"))
        assertSame(a, holder.state.value.sessionsOf("a"))
    }

    @Test
    fun removingAChatDropsItFromItsServerOnly() {
        val holder = ProjectStateHolder()
        holder.setServerSessions("a", listOf(chat("a1", "A")))
        holder.setServerSessions("b", listOf(chat("b1", "B"), chat("b2", "B2")))
        holder.removeSession("b1")
        assertEquals(listOf("b2"), holder.state.value.sessionsOf("b").map { it.id })
        assertEquals(listOf("a1"), holder.state.value.sessionsOf("a").map { it.id })
    }
}
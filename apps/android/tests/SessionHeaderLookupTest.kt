package com.console.mobile

import com.console.mobile.data.repo.findSessionHeader
import com.console.mobile.data.store.ProjectState
import com.console.mobile.data.store.ProjectStateHolder
import console.v1.SessionHeader
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Test

/** A chat on another server still has a title, because the lookup reads that server's list. */
class SessionHeaderLookupTest {
    private fun chat(id: String, title: String) = SessionHeader(id = id, title = title)

    @Test
    fun aChatInTheActiveListIsFoundThere() {
        val header = findSessionHeader("a1", listOf(chat("a1", "Active")), mapOf("b" to listOf(chat("b1", "Other"))))
        assertEquals("Active", header?.title)
    }

    @Test
    fun aChatOnlyAnotherServerListsIsStillFound() {
        val header = findSessionHeader("b1", listOf(chat("a1", "Active")), mapOf("b" to listOf(chat("b1", "Other"))))
        assertEquals("Other", header?.title)
    }

    @Test
    fun anUnknownChatHasNoHeader() {
        assertNull(findSessionHeader("zz", listOf(chat("a1", "x")), mapOf("b" to listOf(chat("b1", "y")))))
    }

    @Test
    fun patchingAChatOnAnotherServerUpdatesThatServersCachedList() {
        val holder = ProjectStateHolder(
            ProjectState(
                sessions = listOf(chat("a1", "A")),
                sessionsByEnv = mapOf("a" to listOf(chat("a1", "A")), "b" to listOf(chat("b1", "Old"))),
            ),
        )
        holder.patchSession("b1", chat("b1", "Renamed"))
        assertEquals("Renamed", holder.state.value.sessionsByEnv["b"]!!.single().title)
        assertEquals("A", holder.state.value.sessions.single().title)
    }

    @Test
    fun patchingLeavesListsWithoutThatChatUntouched() {
        val a = listOf(chat("a1", "A"))
        val holder = ProjectStateHolder(ProjectState(sessions = a, sessionsByEnv = mapOf("a" to a, "b" to listOf(chat("b1", "B")))))
        holder.patchSession("b1", chat("b1", "B2"))
        assertSame(a, holder.state.value.sessions)
    }
}

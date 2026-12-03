package com.console.mobile

import com.console.mobile.data.repo.owningServerId
import console.v1.SessionHeader
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** Which server a chat's calls go to. */
class ChatOwnerTest {
    private fun chat(id: String) = SessionHeader(id = id)

    @Test
    fun aChatInTheActiveListBelongsToTheActiveServer() {
        assertEquals("a", owningServerId("c1", "a", listOf(chat("c1")), mapOf("b" to listOf(chat("c2")))))
    }

    @Test
    fun aChatOnlyAnotherServerListsBelongsToThatServer() {
        assertEquals("b", owningServerId("c2", "a", listOf(chat("c1")), mapOf("b" to listOf(chat("c2")))))
    }

    @Test
    fun theActiveServerWinsWhenTwoServersReportTheSameChat() {
        assertEquals("a", owningServerId("c1", "a", listOf(chat("c1")), mapOf("b" to listOf(chat("c1")))))
    }

    @Test
    fun aChatNoServerListsHasNoOwner() {
        assertNull(owningServerId("new", "a", listOf(chat("c1")), mapOf("b" to listOf(chat("c2")))))
    }

    @Test
    fun withNoActiveServerTheCachedListsStillAnswer() {
        assertEquals("b", owningServerId("c2", null, emptyList(), mapOf("b" to listOf(chat("c2")))))
    }
}

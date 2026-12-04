package com.console.mobile

import com.console.mobile.data.repo.owningServerId
import console.v1.SessionListItem
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** Which server a chat's calls go to: the first saved server whose list has it. */
class ChatOwnerTest {
    private fun chat(id: String) = SessionListItem(id = id)
    private val order = listOf("a", "b")

    @Test
    fun aChatBelongsToTheServerThatListsIt() {
        val lists = mapOf("a" to listOf(chat("c1")), "b" to listOf(chat("c2")))
        assertEquals("a", owningServerId("c1", order, lists))
        assertEquals("b", owningServerId("c2", order, lists))
    }

    @Test
    fun theFirstSavedServerWinsWhenTwoReportTheSameChat() {
        val lists = mapOf("a" to listOf(chat("c1")), "b" to listOf(chat("c1")))
        assertEquals("a", owningServerId("c1", order, lists))
        assertEquals("b", owningServerId("c1", listOf("b", "a"), lists))
    }

    @Test
    fun aChatNoServerListsHasNoOwner() {
        assertNull(owningServerId("new", order, mapOf("a" to listOf(chat("c1")))))
    }

    @Test
    fun aListForAServerNoLongerSavedStillAnswers() {
        assertEquals("gone", owningServerId("c9", order, mapOf("gone" to listOf(chat("c9")))))
    }

    @Test
    fun aBannersHintAnswersWhenNoListHasTheChatYet() {
        assertEquals("b", owningServerId("c9", order, mapOf("a" to listOf(chat("c1"))), hint = "b"))
    }

    @Test
    fun aLoadedListBeatsTheBannersHint() {
        assertEquals("a", owningServerId("c1", order, mapOf("a" to listOf(chat("c1"))), hint = "b"))
    }
}
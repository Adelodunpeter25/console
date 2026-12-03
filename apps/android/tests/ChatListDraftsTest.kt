package com.console.mobile

import com.console.mobile.core.chat.ChatSessionState
import com.console.mobile.core.chat.TranscriptTurn
import com.console.mobile.core.chat.draftChatIds
import com.console.mobile.core.chat.draftChatsForList
import com.console.mobile.data.store.SessionStateHolder
import com.console.mobile.data.model.SessionStatus
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The chat list must not rebuild because a running chat streams text. These
 * pin what the list is allowed to depend on: unsent drafts and nothing else.
 */
class ChatListDraftsTest {
    private val draft = ChatSessionState(input = "half-written", draftUpdatedAt = 1L)

    @Test
    fun streamingTextInAChatDoesNotChangeWhatTheListSees() {
        val before = mapOf("a" to ChatSessionState(streamingText = "he"), "d" to draft)
        val after = mapOf("a" to ChatSessionState(streamingText = "hello wor"), "d" to draft)
        assertEquals(draftChatsForList(before), draftChatsForList(after))
        assertEquals(draftChatIds(before), draftChatIds(after))
    }

    @Test
    fun aChatWithTurnsIsNotListedAsADraftRow() {
        val withTurns = draft.copy(turns = listOf(TranscriptTurn(id = "t1")))
        assertTrue(draftChatsForList(mapOf("a" to withTurns)).isEmpty())
    }

    @Test
    fun theNewChatComposerIsNotARow() {
        assertTrue(draftChatsForList(mapOf("new-chat:draft" to draft)).isEmpty())
    }

    @Test
    fun aDraftOnAChatWithHistoryStillGetsItsPencil() {
        val withTurns = draft.copy(turns = listOf(TranscriptTurn(id = "t1")))
        assertEquals(setOf("a"), draftChatIds(mapOf("a" to withTurns)))
    }

    @Test
    fun typingAnotherLetterIsAChangeTheListSees() {
        val before = mapOf("a" to draft)
        val after = mapOf("a" to draft.copy(input = "half-written!"))
        assertTrue(draftChatsForList(before) != draftChatsForList(after))
    }

    @Test
    fun manyStatusesAreSetInOneUpdate() {
        val holder = SessionStateHolder()
        holder.setStatuses(mapOf("a" to SessionStatus.Done, "b" to SessionStatus.Working))
        assertEquals(setOf("a", "b"), holder.statuses.value.keys)
        assertEquals(SessionStatus.Working, holder.statuses.value["b"])
    }
}

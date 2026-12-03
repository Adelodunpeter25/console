package com.console.mobile

import com.console.mobile.data.repo.onServer
import com.console.mobile.data.repo.startingServerFor
import com.console.mobile.data.store.SessionViewState
import console.v1.ProjectInfo
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Test

/** A new chat names its server in the composer; nothing is guessed from a hidden default. */
class NewChatServerTest {
    private val saved = listOf("a", "b", "c")

    @Test
    fun startsOnHomesFilterServerWhenOneIsSet() {
        assertEquals("b", startingServerFor(filterServer = "b", lastChatServer = "c", saved = saved))
    }

    @Test
    fun withNoFilterStartsOnTheLastOpenedChatsServer() {
        assertEquals("c", startingServerFor(filterServer = null, lastChatServer = "c", saved = saved))
    }

    @Test
    fun withNeitherStartsOnTheFirstSavedServer() {
        assertEquals("a", startingServerFor(filterServer = null, lastChatServer = null, saved = saved))
    }

    @Test
    fun aFilterServerThatIsNoLongerSavedFallsThroughToTheLastChat() {
        assertEquals("c", startingServerFor(filterServer = "gone", lastChatServer = "c", saved = saved))
    }

    @Test
    fun aLastChatServerThatIsNoLongerSavedFallsThroughToTheFirst() {
        assertEquals("a", startingServerFor(filterServer = null, lastChatServer = "gone", saved = saved))
    }

    @Test
    fun noSavedServerMeansNoStartingServer() {
        assertNull(startingServerFor(filterServer = "a", lastChatServer = "b", saved = emptyList()))
    }

    private fun project(id: String, path: String) = ProjectInfo(id = id, name = id, path = path)

    @Test
    fun changingServerReplacesTheProjectWithTheNewServersFirstOne() {
        val before = SessionViewState(serverId = "a", projectId = "pa", sessionCwd = "/a/repo")
        val after = before.onServer("b", project("pb", "/b/repo"))
        assertEquals("b", after.serverId)
        assertEquals("pb", after.projectId)
        assertEquals("/b/repo", after.sessionCwd)
    }

    @Test
    fun changingServerDropsWorktreeBranchAndModelPicksOfTheOldServer() {
        val before = SessionViewState(
            serverId = "a", projectId = "pa", sessionCwd = "/a/repo",
            worktreePending = true, worktreeBase = "main", worktreeBranch = "New worktree",
            sessionModelId = "opus", sessionProvider = "claude", thinkingLevel = "high",
        )
        val after = before.onServer("b", null)
        assertEquals(false, after.worktreePending)
        assertNull(after.worktreeBase)
        assertNull(after.worktreeBranch)
        assertNull(after.sessionModelId)
        assertNull(after.sessionProvider)
        assertNull(after.thinkingLevel)
        assertNull(after.projectId)
        assertNull(after.sessionCwd)
    }

    @Test
    fun pickingTheSameServerAgainChangesNothing() {
        val before = SessionViewState(serverId = "a", projectId = "pa", sessionCwd = "/a/repo", sessionModelId = "opus")
        assertSame(before, before.onServer("a", project("other", "/other")))
    }

    @Test
    fun changingServerKeepsTheApprovalModeTheUserChose() {
        val before = SessionViewState(serverId = "a", approvalMode = "auto")
        assertEquals("auto", before.onServer("b", null).approvalMode)
    }
}

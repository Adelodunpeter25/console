package com.console.mobile

import com.console.mobile.data.repo.mergeServerLists
import com.console.mobile.data.store.Environment
import com.console.mobile.data.store.ProjectState
import console.v1.ProjectInfo
import console.v1.SessionListItem
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** The home list is a pure merge of every server's lists, in saved order. */
class MergeServerListsTest {
    private val a = Environment("a", "Alpha", "http://a")
    private val b = Environment("b", "Beta", "http://b")
    private fun chat(id: String, project: String? = null) = SessionListItem(id = id, project_id = project)
    private fun project(id: String) = ProjectInfo(id = id, name = id)

    private val sessions = mapOf("a" to listOf(chat("a1", "pa"), chat("a2")), "b" to listOf(chat("b1", "pb")))
    private val projects = mapOf("a" to listOf(project("pa")), "b" to listOf(project("pb")))

    @Test
    fun everyServersChatsAreMergedInSavedOrder() {
        val merged = mergeServerLists(listOf(a, b), sessions, projects, null, null)
        assertEquals(listOf("a1", "a2", "b1"), merged.sessions.map { it.id })
        assertEquals(listOf("pa", "pb"), merged.projects.map { it.id })
    }

    @Test
    fun eachChatKnowsItsServer() {
        val merged = mergeServerLists(listOf(a, b), sessions, projects, null, null)
        assertEquals("Alpha", merged.serverOf["a1"]?.name)
        assertEquals("Beta", merged.serverOf["b1"]?.name)
    }

    @Test
    fun theServerFilterLimitsTheMergeToOneServer() {
        val merged = mergeServerLists(listOf(a, b), sessions, projects, "b", null)
        assertEquals(listOf("b1"), merged.sessions.map { it.id })
        assertEquals(listOf("pb"), merged.projects.map { it.id })
    }

    @Test
    fun theProjectFilterKeepsOnlyThatProjectsChats() {
        val merged = mergeServerLists(listOf(a, b), sessions, projects, null, "pa")
        assertEquals(listOf("a1"), merged.sessions.map { it.id })
    }

    @Test
    fun aRepeatedChatIdIsKeptOnceFromTheFirstServer() {
        val dup = mapOf("a" to listOf(chat("x")), "b" to listOf(chat("x")))
        val merged = mergeServerLists(listOf(a, b), dup, emptyMap(), null, null)
        assertEquals(1, merged.sessions.size)
        assertEquals("Alpha", merged.serverOf["x"]?.name)
    }

    @Test
    fun aServerWithNothingLoadedYetAddsNothing() {
        val merged = mergeServerLists(listOf(a, b), mapOf("a" to listOf(chat("a1"))), emptyMap(), null, null)
        assertEquals(listOf("a1"), merged.sessions.map { it.id })
    }

    @Test
    fun aChatSeesTheProjectsOfItsOwnServer() {
        val state = ProjectState(sessionsByServer = sessions, projectsByServer = projects)
        assertEquals(listOf("pb"), state.projectsForChat("b1", "a").map { it.id })
        assertEquals(listOf("pa"), state.projectsForChat("a1", "b").map { it.id })
    }

    @Test
    fun aNewChatSeesTheProjectsOfTheServerItIsGoingTo() {
        val state = ProjectState(sessionsByServer = sessions, projectsByServer = projects)
        assertEquals(listOf("pb"), state.projectsForChat("new-chat:draft", "b").map { it.id })
    }

    @Test
    fun allProjectsAreListedOnceAcrossServers() {
        val state = ProjectState(projectsByServer = mapOf("a" to listOf(project("p")), "b" to listOf(project("p"), project("q"))))
        assertEquals(listOf("p", "q"), state.allProjects.map { it.id })
        assertTrue(ProjectState().allProjects.isEmpty())
    }

    private fun keyed(id: String, key: String, path: String) = ProjectInfo(id = id, name = id, path = path, project_key = key)

    @Test
    fun theSameRepoOnTwoServersIsOneProjectWithEveryChatUnderIt() {
        val both = mapOf(
            "a" to listOf(chat("a1", "pa"), chat("a2", "pa")),
            "b" to listOf(chat("b1", "pb"), chat("b2", "pb"), chat("b3", "pb")),
        )
        val keyedProjects = mapOf(
            "a" to listOf(keyed("pa", "remote:github.com/o/r", "/a/r")),
            "b" to listOf(keyed("pb", "remote:github.com/o/r", "/b/r")),
        )
        val merged = mergeServerLists(listOf(a, b), both, keyedProjects, null, null)
        assertEquals(listOf("pa"), merged.projects.map { it.id })
        assertEquals(5, merged.sessions.size)
        assertTrue(merged.sessions.all { it.project_id == "pa" })
        assertEquals("Beta", merged.serverOf["b2"]?.name)
    }

    @Test
    fun theProjectFilterOnAJoinedGroupKeepsChatsFromEveryServer() {
        val both = mapOf("a" to listOf(chat("a1", "pa")), "b" to listOf(chat("b1", "pb")))
        val keyedProjects = mapOf(
            "a" to listOf(keyed("pa", "remote:x/y", "/a")),
            "b" to listOf(keyed("pb", "remote:x/y", "/b")),
        )
        val merged = mergeServerLists(listOf(a, b), both, keyedProjects, null, "pa")
        assertEquals(listOf("a1", "b1"), merged.sessions.map { it.id })
    }

    @Test
    fun onlyTheDisplayedCopyIsRewritten() {
        val source = chat("b1", "pb")
        val keyedProjects = mapOf(
            "a" to listOf(keyed("pa", "remote:x/y", "/a")),
            "b" to listOf(keyed("pb", "remote:x/y", "/b")),
        )
        val merged = mergeServerLists(listOf(a, b), mapOf("b" to listOf(source)), keyedProjects, null, null)
        assertEquals("pa", merged.sessions[0].project_id)
        assertEquals("pb", source.project_id)
    }

    @Test
    fun differentReposStayApart() {
        val keyedProjects = mapOf(
            "a" to listOf(keyed("pa", "remote:x/one", "/a")),
            "b" to listOf(keyed("pb", "remote:x/two", "/b")),
        )
        assertEquals(2, mergeServerLists(listOf(a, b), emptyMap(), keyedProjects, null, null).projects.size)
    }

    @Test
    fun aServerWithNoKeyJoinsNothing() {
        val keyedProjects = mapOf(
            "a" to listOf(keyed("pa", "remote:x/y", "/a")),
            "b" to listOf(keyed("pb", "", "/b")),
        )
        assertEquals(2, mergeServerLists(listOf(a, b), emptyMap(), keyedProjects, null, null).projects.size)
    }

    @Test
    fun aKeyUsedTwiceOnOneServerIsNotMerged() {
        val keyedProjects = mapOf(
            "a" to listOf(keyed("pa1", "remote:x/y", "/a1"), keyed("pa2", "remote:x/y", "/a2")),
            "b" to listOf(keyed("pb", "remote:x/y", "/b")),
        )
        assertEquals(3, mergeServerLists(listOf(a, b), emptyMap(), keyedProjects, null, null).projects.size)
    }

    @Test
    fun aChatFoundByFolderJoinsToo() {
        val byFolder = SessionListItem(id = "b1", cwd = "/b", project_id = null)
        val keyedProjects = mapOf(
            "a" to listOf(keyed("pa", "remote:x/y", "/a")),
            "b" to listOf(keyed("pb", "remote:x/y", "/b")),
        )
        val merged = mergeServerLists(listOf(a, b), mapOf("b" to listOf(byFolder)), keyedProjects, null, null)
        assertEquals("pa", merged.sessions[0].project_id)
    }
}
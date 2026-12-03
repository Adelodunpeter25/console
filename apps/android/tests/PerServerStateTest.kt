package com.console.mobile

import com.console.mobile.data.repo.pickSettingsServer
import com.console.mobile.data.store.AuthStateHolder
import com.console.mobile.data.store.FsStateHolder
import com.console.mobile.data.store.IntegrationsStateHolder
import com.console.mobile.data.store.McpStateHolder
import com.console.mobile.data.store.PerServerState
import com.console.mobile.data.store.ProviderStateHolder
import com.console.mobile.data.store.UsageStateHolder
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Settings-like data is held per server and nothing is cleared when another
 * server is shown. These pin that: each server keeps its own slice, a server
 * nobody loaded has the empty default, and removing one leaves the rest.
 */
class PerServerStateTest {
    @Test
    fun eachServerKeepsItsOwnSlice() {
        val s = PerServerState(emptyList<String>())
        s.set("a", listOf("x"))
        s.set("b", listOf("y", "z"))
        assertEquals(listOf("x"), s.get("a"))
        assertEquals(listOf("y", "z"), s.get("b"))
    }

    @Test
    fun aServerNobodyLoadedHasTheDefault() {
        val s = PerServerState(emptyList<String>())
        assertTrue(s.get("never").isEmpty())
        assertTrue(s.get(null).isEmpty())
    }

    @Test
    fun patchingOneServerLeavesTheOthersAlone() {
        val s = PerServerState(0)
        s.set("a", 1)
        s.set("b", 10)
        s.patch("a") { it + 1 }
        assertEquals(2, s.get("a"))
        assertEquals(10, s.get("b"))
    }

    @Test
    fun patchingAServerWithNoSliceStartsFromTheDefault() {
        val s = PerServerState(5)
        s.patch("new") { it + 1 }
        assertEquals(6, s.get("new"))
    }

    @Test
    fun removingOneServerLeavesTheRest() {
        val s = PerServerState(0)
        s.set("a", 1)
        s.set("b", 2)
        s.remove("a")
        assertEquals(0, s.get("a"))
        assertEquals(2, s.get("b"))
    }

    @Test
    fun theFlowForAServerEmitsItsOwnSlice() = runBlocking {
        val s = PerServerState(0)
        s.set("a", 7)
        s.set("b", 9)
        assertEquals(7, s.flowFor("a").first())
        assertEquals(9, s.flowFor("b").first())
        assertEquals(0, s.flowFor("missing").first())
    }

    @Test
    fun providerDataOfOneServerIsNotSeenOnAnother() {
        val providers = ProviderStateHolder()
        providers.setFavorites("a", setOf("claude:opus"))
        assertEquals(setOf("claude:opus"), providers.stateOf("a").favorites)
        assertTrue(providers.stateOf("b").favorites.isEmpty())
    }

    @Test
    fun theSameModelRoleOnTwoServersStaysSeparate() {
        val providers = ProviderStateHolder()
        providers.setModelRoles("a", mapOf("vision" to "claude/opus"))
        providers.setModelRoles("b", mapOf("vision" to "codex/gpt"))
        assertEquals("claude/opus", providers.stateOf("a").modelRoles["vision"])
        assertEquals("codex/gpt", providers.stateOf("b").modelRoles["vision"])
    }

    @Test
    fun authAndSpeechStatusArePerServer() {
        val auth = AuthStateHolder()
        auth.patch("a") { it.copy(githubBusy = true) }
        assertTrue(auth.stateOf("a").githubBusy)
        assertFalse(auth.stateOf("b").githubBusy)
        assertNull(auth.stateOf("b").sttStatus)
    }

    @Test
    fun usageIsInvalidatedForOneServerOnly() {
        val usage = UsageStateHolder()
        usage.patch("a") { it.copy(reports = mapOf("claude" to null)) }
        usage.patch("b") { it.copy(reports = mapOf("claude" to null)) }
        usage.invalidate("a")
        assertTrue(usage.stateOf("a").reports.isEmpty())
        assertEquals(setOf("claude"), usage.stateOf("b").reports.keys)
    }

    @Test
    fun mcpAndIntegrationsArePerServer() {
        val mcp = McpStateHolder()
        mcp.patch("a") { it.copy(loading = true) }
        assertTrue(mcp.stateOf("a").loading)
        assertFalse(mcp.stateOf("b").loading)
        val integrations = IntegrationsStateHolder()
        integrations.patch("a") { it.copy(loading = true) }
        assertFalse(integrations.stateOf("b").loading)
    }

    @Test
    fun theSameFilePathOnTwoServersDoesNotShareACacheEntry() {
        val fs = FsStateHolder()
        fs.patch("a") { it.copy(fileContentsByPath = mapOf("/repo/README.md" to "from a")) }
        fs.patch("b") { it.copy(fileContentsByPath = mapOf("/repo/README.md" to "from b")) }
        assertEquals("from a", fs.stateOf("a").fileContentsByPath["/repo/README.md"])
        assertEquals("from b", fs.stateOf("b").fileContentsByPath["/repo/README.md"])
        fs.invalidateFile("a", "/repo/README.md")
        assertNull(fs.stateOf("a").fileContentsByPath["/repo/README.md"])
        assertEquals("from b", fs.stateOf("b").fileContentsByPath["/repo/README.md"])
    }

    @Test
    fun clearingEverythingEmptiesEveryServer() {
        val providers = ProviderStateHolder()
        providers.setFavorites("a", setOf("x"))
        providers.setFavorites("b", setOf("y"))
        providers.clear()
        assertTrue(providers.stateOf("a").favorites.isEmpty())
        assertTrue(providers.stateOf("b").favorites.isEmpty())
    }

    @Test
    fun providerResolutionReadsTheNamedServersCatalogOnly() {
        val providers = ProviderStateHolder()
        assertEquals("fallback", providers.resolveProvider("a", "some-model", "fallback"))
    }

    // --- the Settings server selector ---

    @Test
    fun settingsOpensOnTheFirstSavedServerWhenNothingWasPicked() {
        assertEquals("a", pickSettingsServer(null, listOf("a", "b")))
    }

    @Test
    fun settingsKeepsAPickedServer() {
        assertEquals("b", pickSettingsServer("b", listOf("a", "b")))
    }

    @Test
    fun aPickedServerThatWasRemovedFallsBackToTheFirst() {
        assertEquals("a", pickSettingsServer("gone", listOf("a", "b")))
    }

    @Test
    fun settingsShowsNothingWhenNoServerIsSaved() {
        assertNull(pickSettingsServer("a", emptyList()))
        assertNull(pickSettingsServer(null, emptyList()))
    }
}

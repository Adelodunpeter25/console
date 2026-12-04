package com.console.mobile

import com.console.mobile.core.notification.StreamPlan
import com.console.mobile.core.notification.planStreams
import com.console.mobile.data.repo.owningServerId
import console.v1.SessionListItem
import org.junit.Assert.assertEquals
import org.junit.Test

/** One notification stream per saved server, kept in step as servers change. */
class NotificationStreamsTest {
    @Test
    fun everySavedServerGetsAStreamAtFirst() {
        val plan = planStreams(mapOf("a" to "http://a", "b" to "http://b"), emptyMap())
        assertEquals(StreamPlan(start = setOf("a", "b"), stop = emptySet()), plan)
    }

    @Test
    fun nothingChangesWhenTheServersDidNotChange() {
        val servers = mapOf("a" to "http://a", "b" to "http://b")
        assertEquals(StreamPlan(emptySet(), emptySet()), planStreams(servers, servers))
    }

    @Test
    fun aNewServerStartsAndLeavesTheOthersRunning() {
        val plan = planStreams(
            mapOf("a" to "http://a", "b" to "http://b"),
            mapOf("a" to "http://a"),
        )
        assertEquals(StreamPlan(start = setOf("b"), stop = emptySet()), plan)
    }

    @Test
    fun aRemovedServerStops() {
        val plan = planStreams(mapOf("a" to "http://a"), mapOf("a" to "http://a", "b" to "http://b"))
        assertEquals(StreamPlan(start = emptySet(), stop = setOf("b")), plan)
    }

    @Test
    fun aServerWhoseAddressChangedRestarts() {
        val plan = planStreams(mapOf("a" to "http://a:9"), mapOf("a" to "http://a:1"))
        assertEquals(StreamPlan(start = setOf("a"), stop = setOf("a")), plan)
    }

    @Test
    fun aBannerNamesTheServerWhenNoListHasTheChatYet() {
        val owner = owningServerId("c9", listOf("a", "b"), mapOf("a" to listOf(SessionListItem(id = "c1"))), hint = "b")
        assertEquals("b", owner)
    }

    @Test
    fun aLoadedListBeatsTheBannersHint() {
        val owner = owningServerId("c1", listOf("a", "b"), mapOf("a" to listOf(SessionListItem(id = "c1"))), hint = "b")
        assertEquals("a", owner)
    }
}
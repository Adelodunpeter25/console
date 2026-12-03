package com.console.mobile

import com.console.mobile.data.api.ApiException
import com.console.mobile.data.api.ServerConnections
import com.console.mobile.data.api.ServerStatus
import com.console.mobile.data.store.Environment
import java.io.IOException
import okhttp3.OkHttpClient
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotSame
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Test

/**
 * The registry hands out one fixed client per server. These tests pin the
 * property that matters: changing or removing one server never touches the
 * address or token another server's client uses.
 */
class ServerConnectionsTest {
    private val tokens = mutableMapOf("http://a:1" to "token-a", "http://b:2" to "token-b")

    private fun registry() = ServerConnections(
        callClient = OkHttpClient(),
        tokenFor = { url -> tokens[url] },
        resolve = { it },
    )

    private fun env(id: String, url: String) = Environment(id = id, name = id, url = url)

    @Test
    fun eachServerKeepsItsOwnAddressAndToken() {
        val servers = registry()
        servers.sync(listOf(env("a", "http://a:1"), env("b", "http://b:2")))
        assertEquals("http://a:1", servers.get("a")!!.baseUrl())
        assertEquals("token-a", servers.get("a")!!.authToken())
        assertEquals("http://b:2", servers.get("b")!!.baseUrl())
        assertEquals("token-b", servers.get("b")!!.authToken())
    }

    @Test
    fun changingOneServersAddressLeavesTheOtherAlone() {
        val servers = registry()
        servers.sync(listOf(env("a", "http://a:1"), env("b", "http://b:2")))
        val before = servers.get("a")!!
        servers.sync(listOf(env("a", "http://a:1"), env("b", "http://b:9")))
        assertSame(before, servers.get("a"))
        assertEquals("http://b:9", servers.get("b")!!.baseUrl())
    }

    @Test
    fun aChangedAddressBuildsANewConnectionAndLeavesTheOldOneUntouched() {
        val servers = registry()
        servers.upsert(env("a", "http://a:1"))
        val old = servers.get("a")!!
        servers.upsert(env("a", "http://a:7"))
        assertNotSame(old, servers.get("a"))
        assertEquals("http://a:1", old.baseUrl())
        assertEquals("http://a:7", servers.get("a")!!.baseUrl())
    }

    @Test
    fun anUnchangedAddressKeepsTheSameConnection() {
        val servers = registry()
        val first = servers.upsert(env("a", "http://a:1"))
        assertSame(first, servers.upsert(env("a", "http://a:1/")))
    }

    @Test
    fun syncDropsServersThatAreNoLongerSaved() {
        val servers = registry()
        servers.sync(listOf(env("a", "http://a:1"), env("b", "http://b:2")))
        servers.sync(listOf(env("a", "http://a:1")))
        assertNull(servers.get("b"))
        assertEquals("http://a:1", servers.get("a")!!.baseUrl())
    }

    @Test
    fun anUnpairedServerHasNoToken() {
        val servers = registry()
        servers.upsert(env("c", "http://c:3"))
        assertNull(servers.get("c")!!.authToken())
    }

    @Test
    fun aTunnelAddressIsResolvedThroughTheResolver() {
        val servers = ServerConnections(
            callClient = OkHttpClient(),
            tokenFor = { null },
            resolve = { if (it.startsWith("console-iroh://")) "http://127.0.0.1:5555" else it },
        )
        servers.upsert(env("i", "console-iroh://node"))
        assertEquals("http://127.0.0.1:5555", servers.get("i")!!.baseUrl())
    }

    @Test
    fun failuresAreSortedByWhatTheySayAboutTheServer() {
        assertEquals(ServerStatus.Online, ServerConnections.classify(null))
        assertEquals(ServerStatus.Unauthorized, ServerConnections.classify(ApiException("no", code = "401")))
        assertEquals(ServerStatus.Online, ServerConnections.classify(ApiException("boom", code = "500")))
        assertEquals(ServerStatus.Offline, ServerConnections.classify(IOException("refused")))
    }

    @Test
    fun reportedStatusIsPerServer() {
        val servers = registry()
        servers.sync(listOf(env("a", "http://a:1"), env("b", "http://b:2")))
        assertEquals(ServerStatus.Unknown, servers.status("a"))
        servers.report("a", IOException("down"))
        servers.report("b", null)
        assertEquals(ServerStatus.Offline, servers.status("a"))
        assertEquals(ServerStatus.Online, servers.status("b"))
    }

    @Test
    fun aChangedAddressForgetsTheOldStatus() {
        val servers = registry()
        servers.upsert(env("a", "http://a:1"))
        servers.report("a", IOException("down"))
        servers.upsert(env("a", "http://a:7"))
        assertEquals(ServerStatus.Unknown, servers.status("a"))
    }
}

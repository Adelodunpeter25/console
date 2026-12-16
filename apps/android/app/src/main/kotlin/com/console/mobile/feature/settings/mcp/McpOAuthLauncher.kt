package com.console.mobile.feature.settings.mcp

import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.browser.customtabs.CustomTabsIntent
import com.console.mobile.data.model.isConnected
import com.console.mobile.data.model.needsAuth
import com.console.mobile.data.repo.McpRepository
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext
import java.io.BufferedReader
import java.io.InputStreamReader
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.net.SocketTimeoutException
import java.nio.charset.StandardCharsets
import kotlin.coroutines.coroutineContext

/**
 * Browser OAuth for MCP servers, mirroring [com.console.mobile.feature.settings.OAuthLoginLauncher]
 * but against the MCP endpoints: the app binds its own loopback, passes it as
 * `redirectUri` on connect, opens the server-issued `authUrl`, captures the
 * provider redirect locally, and forwards code+state+iss to
 * `POST /api/mcp/servers/:id/oauth/callback`. The server performs the code
 * exchange and persists the token — the secret never touches the client.
 *
 * The loopback port is ephemeral (unlike provider login's fixed ports), so
 * concurrent provider and MCP sign-ins can never steal each other's
 * redirects.
 */
object McpOAuthLauncher {
    /** One active browser flow per MCP server: a second tap must not orphan a listener. */
    private val active = java.util.Collections.synchronizedSet(mutableSetOf<String>())

    /** Matches the server's 10-minute auth window so the client never gives up first. */
    private const val CALLBACK_TIMEOUT_MS = 600_000L
    private const val ACCEPT_POLL_MS = 500L

    private const val SUCCESS_PAGE =
        "<!DOCTYPE html><html><head><title>Signed in</title></head>" +
            "<body style=\"font-family:-apple-system,BlinkMacSystemFont,sans-serif;background:#18181b;color:#f4f4f5;display:flex;align-items:center;justify-content:center;height:90vh;margin:0;\">" +
            "<div style=\"text-align:center;padding:32px;background:#27272a;border-radius:12px;border:1px solid #3f3f46;\">" +
            "<h2 style=\"margin:0 0 8px 0;color:#22c55e;\">Authentication successful!</h2>" +
            "<p style=\"margin:0;color:#a1a1aa;\">You can close this tab and return to Console.</p>" +
            "</div></body></html>"

    private const val FAILURE_PAGE =
        "<!DOCTYPE html><html><head><title>Sign-in failed</title></head>" +
            "<body style=\"font-family:-apple-system,BlinkMacSystemFont,sans-serif;background:#18181b;color:#f4f4f5;display:flex;align-items:center;justify-content:center;height:90vh;margin:0;\">" +
            "<div style=\"text-align:center;padding:32px;background:#27272a;border-radius:12px;border:1px solid #3f3f46;\">" +
            "<h2 style=\"margin:0 0 8px 0;color:#ef4444;\">Sign-in failed</h2>" +
            "<p style=\"margin:0;color:#a1a1aa;\">Return to Console and try again.</p>" +
            "</div></body></html>"

    private data class Callback(
        val code: String?,
        val state: String,
        val error: String?,
        val iss: String?,
    )

    /**
     * Runs the full connect-and-authorize flow: binds a loopback, starts the
     * server-side connect with it as `redirectUri`, opens the issued
     * `authUrl` when the row reaches `needs_auth`, captures the provider
     * redirect locally, forwards it, and waits for the terminal state.
     * Throws [IllegalStateException] with a user-presentable message when the
     * flow fails or ends without connecting.
     */
    suspend fun connectAndAuthorize(
        context: Context,
        mcpRepo: McpRepository,
        serverId: String,
        mcpId: String,
    ) {
        if (!active.add(mcpId)) {
            throw IllegalStateException("A sign-in for this server is already in progress.")
        }
        withContext(Dispatchers.IO) {
            val (server, redirectUri) = bindCallback()
            try {
                val settled =
                    mcpRepo.startConnect(serverId, mcpId, redirectUri)
                        ?: throw IllegalStateException("Could not start MCP sign-in.")
                if (settled.isConnected) return@withContext
                if (settled.status == "connecting") {
                    throw IllegalStateException("Timed out waiting for the MCP server to start sign-in.")
                }
                val authUrl = settled.auth_url
                if (!settled.needsAuth || authUrl.isNullOrBlank()) {
                    throw IllegalStateException(
                        settled.error?.takeIf { it.isNotBlank() }
                            ?: "The MCP server did not request browser sign-in.",
                    )
                }
                val expectedState =
                    stateOf(authUrl)
                        ?: throw IllegalStateException(
                            "The MCP server's sign-in link is missing its state parameter.",
                        )
                launchAuthTab(context, authUrl)
                val callback =
                    awaitCallback(server, expectedState)
                        ?: throw IllegalStateException("The local sign-in listener timed out before the browser returned. Return to Console and try again.")
                val forwarded =
                    mcpRepo.forwardOAuthCallback(
                        serverId,
                        mcpId,
                        state = callback.state,
                        code = callback.code,
                        error = callback.error,
                        iss = callback.iss,
                    )
                if (!forwarded) {
                    throw IllegalStateException("Could not forward the sign-in result to the server.")
                }
                val terminal =
                    mcpRepo.awaitTerminal(serverId, mcpId)
                        ?: throw IllegalStateException("Timed out waiting for the MCP server to connect.")
                if (!terminal.isConnected) {
                    throw IllegalStateException(
                        terminal.error?.takeIf { it.isNotBlank() } ?: "MCP sign-in did not complete.",
                    )
                }
            } finally {
                active.remove(mcpId)
                runCatching { server.close() }
            }
        }
    }

    private suspend fun launchAuthTab(
        context: Context,
        authUrl: String,
    ) {
        withContext(Dispatchers.Main) {
            val tab =
                CustomTabsIntent
                    .Builder()
                    .setShowTitle(true)
                    .build()
            if (context !is Activity) {
                tab.intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            }
            try {
                tab.launchUrl(context, Uri.parse(authUrl))
            } catch (e: ActivityNotFoundException) {
                throw IllegalStateException(
                    "No browser is installed on this device. Install a browser and try again.",
                    e,
                )
            }
        }
    }

    private fun stateOf(authUrl: String): String? {
        val query = Uri.parse(authUrl).encodedQuery?.takeIf { it.isNotEmpty() } ?: return null
        return parseQuery(query)["state"]?.takeIf { it.isNotEmpty() }
    }

    private fun parseQuery(query: String): Map<String, String> =
        query
            .split('&')
            .mapNotNull { part ->
                if (part.isEmpty()) return@mapNotNull null
                val key = Uri.decode(part.substringBefore('='))
                if (key.isEmpty()) null else key to Uri.decode(part.substringAfter('=', ""))
            }.toMap()

    /**
     * Binds an ephemeral loopback port and returns its callback URL for
     * `redirectUri`. The socket stays open in the returned pair until the
     * caller closes it after the flow settles.
     */
    private fun bindCallback(): Pair<ServerSocket, String> {
        val server =
            try {
                ServerSocket(0, 8, InetAddress.getByName("127.0.0.1"))
            } catch (e: Exception) {
                throw IllegalStateException(
                    "Could not open a local callback listener: ${e.message ?: "unknown error"}",
                    e,
                )
            }
        val port = server.localPort
        if (port !in 1..65535) {
            runCatching { server.close() }
            throw IllegalStateException("Could not determine the local callback port.")
        }
        return server to "http://127.0.0.1:$port/callback"
    }

    private suspend fun awaitCallback(
        server: ServerSocket,
        expectedState: String,
    ): Callback? {
        val deadline = System.currentTimeMillis() + CALLBACK_TIMEOUT_MS
        while (System.currentTimeMillis() < deadline) {
            coroutineContext.ensureActive()
            server.soTimeout = minOf(deadline - System.currentTimeMillis(), ACCEPT_POLL_MS).toInt().coerceAtLeast(1)
            val client =
                try {
                    server.accept()
                } catch (_: SocketTimeoutException) {
                    continue
                }
            client.use { socket -> handleRequest(socket, expectedState)?.let { return it } }
        }
        return null
    }

    /**
     * Handles one inbound request. Returns the callback on success, or null if
     * this was not the provider redirect (favicon probe, request for another
     * path, …) and we should keep waiting.
     */
    private fun handleRequest(
        client: Socket,
        expectedState: String,
    ): Callback? {
        client.soTimeout = 4_000
        val reader = BufferedReader(InputStreamReader(client.getInputStream(), StandardCharsets.ISO_8859_1))
        val requestLine =
            try {
                reader.readLine()
            } catch (_: Exception) {
                null
            } ?: return null

        val query = requestLine.substringAfter('?', "").substringBefore(' ').trim()
        if (query.isEmpty()) {
            respond(client, 404, FAILURE_PAGE)
            return null
        }
        val params = parseQuery(query)
        val state = params["state"].orEmpty()
        if (state.isEmpty()) {
            respond(client, 400, FAILURE_PAGE)
            return null
        }
        if (state != expectedState) {
            respond(client, 400, FAILURE_PAGE)
            throw IllegalStateException("The browser returned a sign-in for a different request. Return to Console and try again.")
        }
        val code = params["code"]?.takeIf { it.isNotEmpty() }
        val error = params["error"]?.takeIf { it.isNotEmpty() }
        if (code == null && error == null) {
            respond(client, 400, FAILURE_PAGE)
            return null
        }
        val iss = params["iss"]?.takeIf { it.isNotEmpty() }
        respond(client, 200, if (error != null) FAILURE_PAGE else SUCCESS_PAGE)
        return Callback(code = code, state = state, error = error, iss = iss)
    }

    private fun respond(
        client: Socket,
        status: Int,
        body: String,
    ) {
        val reason =
            when (status) {
                200 -> "OK"
                404 -> "Not Found"
                else -> "Bad Request"
            }
        val bodyBytes = body.toByteArray(StandardCharsets.UTF_8)
        val head =
            buildString {
                append("HTTP/1.1 ")
                    .append(status)
                    .append(' ')
                    .append(reason)
                    .append("\r\n")
                append("Content-Type: text/html; charset=utf-8\r\n")
                append("Content-Length: ").append(bodyBytes.size).append("\r\n")
                append("Connection: close\r\n\r\n")
            }.toByteArray(StandardCharsets.ISO_8859_1)
        runCatching {
            val out = client.getOutputStream()
            out.write(head)
            out.write(bodyBytes)
            out.flush()
        }
    }
}

package com.console.mobile.data.repo

import console.v1.GitBranchesResponse
import console.v1.GitStatusSummary
import console.v1.ProjectInfo
import com.squareup.moshi.Moshi
import com.squareup.wire.WireJsonAdapterFactory
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.callbackFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import okhttp3.HttpUrl.Companion.toHttpUrl
import okhttp3.OkHttpClient
import okhttp3.Request
import java.io.BufferedReader
import java.io.InputStreamReader

class GitRepository(
    private val servers: SettingsServers,
    private val router: ChatServerRouter,
    private val httpClient: OkHttpClient,
) {
    /** The chat's server when a chat is named, else the given server. */
    private fun connectionFor(sessionId: String?, serverId: String?) =
        (sessionId?.let { router.serverIdFor(it) } ?: serverId)?.let { servers.connection(it) }
            ?: throw com.console.mobile.data.api.ApiException("No server is saved.")

    private val statusAdapter = Moshi.Builder().add(WireJsonAdapterFactory()).build()
        .adapter(GitStatusSummary::class.java)

    // Lives with the repository so the home screen keeps showing the last known
    // branches when re-entered instead of refetching from scratch.
    private val _projectBranches = MutableStateFlow<Map<String, String>>(emptyMap())
    val projectBranches: StateFlow<Map<String, String>> = _projectBranches

    /** Live git status via GET /api/git/status/watch SSE; the server sends a snapshot on subscribe. */
    fun watchStatus(path: String, sessionId: String? = null, serverId: String? = null): Flow<GitStatusSummary> = callbackFlow {
        val connection = connectionFor(sessionId, serverId)
        val baseUrl = connection.baseUrl()
        val token = connection.authToken()
        val url = baseUrl.trimEnd('/').toHttpUrl().newBuilder()
            .addEncodedPathSegments("api/git/status/watch")
            .addQueryParameter("path", path)
            .build()
        val req = Request.Builder().url(url)
            .addHeader("Accept", "text/event-stream")
            .addHeader("Cache-Control", "no-cache")
        token?.let { req.addHeader("Authorization", "Bearer $it") }
        val call = httpClient.newCall(req.build())
        val job = launch(Dispatchers.IO) {
            try {
                call.execute().use { response ->
                    if (!response.isSuccessful) return@use
                    val reader = BufferedReader(InputStreamReader(response.body?.byteStream() ?: return@use, Charsets.UTF_8))
                    var line: String?
                    while (reader.readLine().also { line = it } != null) {
                        val l = line?.trim() ?: continue
                        if (!l.startsWith("data:")) continue
                        val raw = l.substring(5).trim()
                        if (raw.isEmpty()) continue
                        runCatching { statusAdapter.fromJson(raw) }.getOrNull()?.let { trySend(it) }
                    }
                }
            } catch (_: Exception) {
            }
            close()
        }
        awaitClose {
            job.cancel()
            call.cancel()
        }
    }

    /** Keeps [projectBranches] current for these projects until cancelled, reconnecting if a stream drops. */
    suspend fun watchProjectBranches(projectsByServer: Map<String, List<ProjectInfo>>) = coroutineScope {
        projectsByServer.forEach { (serverId, projects) -> projects.forEach { project ->
            launch {
                while (isActive) {
                    watchStatus(project.path, serverId = serverId).collect { status ->
                        if (status.branch.isNotBlank()) {
                            _projectBranches.update { it + (project.id to status.branch) }
                        }
                    }
                    delay(3_000)
                }
            }
        } }
    }

    /** [sessionId] names the chat the folder belongs to, so a chat on another server asks its own server. */
    suspend fun listBranches(repoPath: String, sessionId: String? = null, serverId: String? = null): GitBranchesResponse? = withContext(Dispatchers.IO) {
        connectionFor(sessionId, serverId).api.listBranches(repoPath)
    }

    suspend fun checkoutBranch(repoPath: String, branch: String, sessionId: String? = null, serverId: String? = null) = withContext(Dispatchers.IO) {
        connectionFor(sessionId, serverId).api.checkoutBranch(repoPath, branch)
    }

}

package com.console.mobile.data.repo

import com.console.mobile.data.api.ConsoleJson
import com.console.mobile.data.api.ServerConnection
import com.squareup.moshi.Moshi
import com.squareup.wire.WireJsonAdapterFactory
import console.v1.GitBranchesResponse
import console.v1.GitCommitFilesResponse
import console.v1.GitCommitsResponse
import console.v1.GitStatusSummary
import console.v1.ProjectInfo
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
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
import kotlinx.serialization.Serializable
import okhttp3.Call
import okhttp3.HttpUrl
import okhttp3.HttpUrl.Companion.toHttpUrl
import okhttp3.OkHttpClient
import okhttp3.Request
import java.io.BufferedReader
import java.io.InputStreamReader
import java.util.concurrent.atomic.AtomicReference

/**
 * Commits per page. 50 halves the round-trips against git's own default of 30
 * while staying a small payload for a phone.
 */
const val COMMIT_PAGE_SIZE = 50

class GitRepository(
    private val servers: SettingsServers,
    private val router: ChatServerRouter,
    private val httpClient: OkHttpClient,
) {
    /** The chat's server when a chat is named, else the given server. */
    private fun connectionFor(
        sessionId: String?,
        serverId: String?,
    ) = (sessionId?.let { router.serverIdFor(it) } ?: serverId)?.let { servers.connection(it) }
        ?: throw com.console.mobile.data.api
            .ApiException("No server is saved.")

    private val statusAdapter =
        Moshi
            .Builder()
            .add(WireJsonAdapterFactory())
            .build()
            .adapter(GitStatusSummary::class.java)
    private val commitsAdapter =
        Moshi
            .Builder()
            .add(WireJsonAdapterFactory())
            .build()
            .adapter(GitCommitsResponse::class.java)

    // Lives with the repository so the home screen keeps showing the last known
    // branches when re-entered instead of refetching from scratch.
    private val _projectBranches = MutableStateFlow<Map<String, String>>(emptyMap())
    val projectBranches: StateFlow<Map<String, String>> = _projectBranches

    /** Live git status via GET /api/git/status/watch; reconnects when the stream drops. */
    fun watchStatus(
        path: String,
        sessionId: String? = null,
        serverId: String? = null,
    ): Flow<GitStatusSummary> {
        val connection = connectionFor(sessionId, serverId)
        val url =
            connection
                .baseUrl()
                .trimEnd('/')
                .toHttpUrl()
                .newBuilder()
                .addEncodedPathSegments("api/git/status/watch")
                .addQueryParameter("path", path)
                .build()
        return reconnectSse(connection, url) { raw ->
            runCatching { statusAdapter.fromJson(raw) }.getOrNull()
        }
    }

    /** Servers can share a project id, so the live branch is tracked per server. */
    fun projectBranchKey(
        serverId: String,
        projectId: String,
    ) = "$serverId/$projectId"

    /** Keeps [projectBranches] current for these projects until cancelled, over one stream per server. */
    suspend fun watchProjectBranches(projectsByServer: Map<String, List<ProjectInfo>>) =
        coroutineScope {
            projectsByServer.filterValues { it.isNotEmpty() }.forEach { (serverId, projects) ->
                launch {
                    watchBranches(serverId).collect { noteBranch(serverId, it.projectId, it.branch) }
                    // Only a server without the combined stream gets here.
                    projects.forEach { project ->
                        launch {
                            watchStatus(project.path, serverId = serverId).collect { noteBranch(serverId, project.id, it.branch) }
                        }
                    }
                }
            }
        }

    private fun noteBranch(
        serverId: String,
        projectId: String,
        branch: String,
    ) {
        if (branch.isNotBlank()) _projectBranches.update { it + (projectBranchKey(serverId, projectId) to branch) }
    }

    @Serializable
    private data class ProjectBranch(
        val projectId: String,
        val branch: String,
    )

    /** GET /api/projects/branches/watch: every project's branch on one connection. Completes when the server has no such route. */
    private fun watchBranches(serverId: String): Flow<ProjectBranch> {
        val connection = connectionFor(null, serverId)
        val url =
            connection
                .baseUrl()
                .trimEnd('/')
                .toHttpUrl()
                .newBuilder()
                .addEncodedPathSegments("api/projects/branches/watch")
                .build()
        return reconnectSse(connection, url, endOnMissing = true) { raw ->
            runCatching { ConsoleJson.decodeFromString(ProjectBranch.serializer(), raw) }.getOrNull()
        }
    }

    /** [sessionId] names the chat the folder belongs to, so a chat on another server asks its own server. */
    suspend fun listBranches(
        repoPath: String,
        sessionId: String? = null,
        serverId: String? = null,
    ): GitBranchesResponse? =
        withContext(Dispatchers.IO) {
            connectionFor(sessionId, serverId).api.listBranches(repoPath)
        }

    suspend fun checkoutBranch(
        repoPath: String,
        branch: String,
        sessionId: String? = null,
        serverId: String? = null,
    ) = withContext(Dispatchers.IO) {
        connectionFor(sessionId, serverId).api.checkoutBranch(repoPath, branch)
    }

    /**
     * The first page of history, live. GET /api/git/log/watch sends one
     * snapshot on subscribe and one more per commit.
     *
     * The stream is always the unfiltered head of history: its job is "the top
     * changed", and the caller merges by sha. Deeper pages and searches come
     * from [getCommits], fetched on demand.
     */
    fun commits(
        path: String,
        sessionId: String? = null,
        serverId: String? = null,
        limit: Int = COMMIT_PAGE_SIZE,
    ): Flow<GitCommitsResponse> {
        val connection = connectionFor(sessionId, serverId)
        val url =
            connection
                .baseUrl()
                .trimEnd('/')
                .toHttpUrl()
                .newBuilder()
                .addEncodedPathSegments("api/git/log/watch")
                .addQueryParameter("path", path)
                .addQueryParameter("limit", limit.toString())
                .build()
        return reconnectSse(connection, url) { raw ->
            runCatching { commitsAdapter.fromJson(raw) }.getOrNull()
        }
    }

    /**
     * One SSE subscription that reopens whenever the server closes or the
     * connection drops. Both git watches use it: their screens stay mounted,
     * so a one-shot flow would leave the list frozen until the screen was
     * reopened.
     */
    private fun <T> reconnectSse(
        connection: ServerConnection,
        url: HttpUrl,
        endOnMissing: Boolean = false,
        decode: (String) -> T?,
    ): Flow<T> =
        callbackFlow {
            val active = AtomicReference<Call?>(null)
            val job =
                launch(Dispatchers.IO) {
                    var backoff = 1_000L
                    while (isActive) {
                        val request =
                            Request
                                .Builder()
                                .url(url)
                                .addHeader("Accept", "text/event-stream")
                                .addHeader("Cache-Control", "no-cache")
                        connection.authToken()?.let { request.addHeader("Authorization", "Bearer $it") }
                        val call = httpClient.newCall(request.build())
                        active.set(call)
                        try {
                            call.execute().use { response ->
                                if (endOnMissing && response.code == 404) {
                                    close()
                                    return@launch
                                }
                                if (!response.isSuccessful) return@use
                                backoff = 1_000L
                                val reader =
                                    BufferedReader(
                                        InputStreamReader(response.body?.byteStream() ?: return@use, Charsets.UTF_8),
                                    )
                                var line: String?
                                while (reader.readLine().also { line = it } != null) {
                                    val l = line?.trim() ?: continue
                                    if (!l.startsWith("data:")) continue
                                    val raw = l.substring(5).trim()
                                    if (raw.isEmpty()) continue
                                    decode(raw)?.let { trySend(it) }
                                }
                            }
                        } catch (e: CancellationException) {
                            throw e
                        } catch (_: Exception) {
                        } finally {
                            active.compareAndSet(call, null)
                            call.cancel()
                        }
                        if (!isActive) return@launch
                        delay(backoff)
                        backoff = (backoff * 2).coerceAtMost(15_000L)
                    }
                }
            awaitClose {
                job.cancel()
                active.getAndSet(null)?.cancel()
            }
        }

    /** One page of history, at the tip or resumed from [before], optionally filtered. */
    suspend fun getCommits(
        path: String,
        sessionId: String? = null,
        serverId: String? = null,
        before: String? = null,
        query: String? = null,
        limit: Int = COMMIT_PAGE_SIZE,
    ): GitCommitsResponse? =
        withContext(Dispatchers.IO) {
            connectionFor(sessionId, serverId).api.getGitCommits(path, limit, before, query)
        }

    suspend fun getStatus(
        path: String,
        sessionId: String? = null,
        serverId: String? = null,
    ): GitStatusSummary? = withContext(Dispatchers.IO) { connectionFor(sessionId, serverId).api.getGitStatus(path) }

    suspend fun getCommitFiles(
        repoPath: String,
        commit: String,
        sessionId: String? = null,
        serverId: String? = null,
    ): GitCommitFilesResponse? =
        withContext(Dispatchers.IO) {
            connectionFor(sessionId, serverId).api.getGitCommitFiles(repoPath, commit)
        }

    /** The working-tree diff, or one commit's patch when [commit] is set. */
    suspend fun getDiff(
        repoPath: String,
        path: String,
        commit: String?,
        sessionId: String? = null,
        serverId: String? = null,
    ): console.v1.GitDiffResponse? =
        withContext(Dispatchers.IO) {
            try {
                connectionFor(sessionId, serverId).api.getGitDiff(repoPath, path, commit)
            } catch (_: Exception) {
                null
            }
        }
}

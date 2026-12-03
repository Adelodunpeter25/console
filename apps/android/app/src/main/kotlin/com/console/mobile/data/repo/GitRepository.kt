package com.console.mobile.data.repo

import com.console.mobile.data.api.ConsoleApi
import com.console.mobile.data.api.ConsoleApiClient
import console.v1.GitBranchesResponse
import console.v1.GitCommitFilesResponse
import console.v1.GitCommitsResponse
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

/**
 * Commits per page. 50 halves the round-trips against git's own default of 30
 * while staying a small payload for a phone.
 */
const val COMMIT_PAGE_SIZE = 50

class GitRepository(
    private val api: ConsoleApi,
    private val apiClient: ConsoleApiClient,
    private val httpClient: OkHttpClient,
) {
    private val statusAdapter = Moshi.Builder().add(WireJsonAdapterFactory()).build()
        .adapter(GitStatusSummary::class.java)
    private val commitsAdapter = Moshi.Builder().add(WireJsonAdapterFactory()).build()
        .adapter(GitCommitsResponse::class.java)

    // Lives with the repository so the home screen keeps showing the last known
    // branches when re-entered instead of refetching from scratch.
    private val _projectBranches = MutableStateFlow<Map<String, String>>(emptyMap())
    val projectBranches: StateFlow<Map<String, String>> = _projectBranches

    /** Live git status via GET /api/git/status/watch SSE; the server sends a snapshot on subscribe. */
    fun watchStatus(path: String): Flow<GitStatusSummary> = callbackFlow {
        val url = apiClient.baseUrl.trimEnd('/').toHttpUrl().newBuilder()
            .addEncodedPathSegments("api/git/status/watch")
            .addQueryParameter("path", path)
            .build()
        val req = Request.Builder().url(url)
            .addHeader("Accept", "text/event-stream")
            .addHeader("Cache-Control", "no-cache")
        apiClient.authToken?.let { req.addHeader("Authorization", "Bearer $it") }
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
    suspend fun watchProjectBranches(projects: List<ProjectInfo>) = coroutineScope {
        projects.forEach { project ->
            launch {
                while (isActive) {
                    watchStatus(project.path).collect { status ->
                        if (status.branch.isNotBlank()) {
                            _projectBranches.update { it + (project.id to status.branch) }
                        }
                    }
                    delay(3_000)
                }
            }
        }
    }

    suspend fun getStatus(path: String): GitStatusSummary? = withContext(Dispatchers.IO) {
        api.getGitStatus(path)
    }

    /**
     * The first page of history, live. GET /api/git/log/watch sends one
     * snapshot on subscribe and one more per commit.
     *
     * The stream is always the unfiltered head of history: its job is "the top
     * changed", and the caller merges by sha. Deeper pages and searches come
     * from [getCommits], fetched on demand.
     */
    fun commits(path: String, limit: Int = COMMIT_PAGE_SIZE): Flow<GitCommitsResponse> = callbackFlow {
        val url = apiClient.baseUrl.trimEnd('/').toHttpUrl().newBuilder()
            .addEncodedPathSegments("api/git/log/watch")
            .addQueryParameter("path", path)
            .addQueryParameter("limit", limit.toString())
            .build()
        val req = Request.Builder().url(url)
            .addHeader("Accept", "text/event-stream")
            .addHeader("Cache-Control", "no-cache")
        apiClient.authToken?.let { req.addHeader("Authorization", "Bearer $it") }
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
                        runCatching { commitsAdapter.fromJson(raw) }.getOrNull()?.let { trySend(it) }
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

    /** One page of history, at the tip or resumed from [before], optionally filtered. */
    suspend fun getCommits(
        path: String,
        before: String? = null,
        query: String? = null,
        limit: Int = COMMIT_PAGE_SIZE,
    ): GitCommitsResponse? = withContext(Dispatchers.IO) {
        api.getGitCommits(path, limit, before, query)
    }

    suspend fun getCommitFiles(repoPath: String, commit: String): GitCommitFilesResponse? =
        withContext(Dispatchers.IO) { api.getGitCommitFiles(repoPath, commit) }

    /** The working-tree diff, or one commit's patch when [commit] is set. */
    suspend fun getDiff(repoPath: String, path: String, commit: String?): String? =
        withContext(Dispatchers.IO) {
            try {
                api.getGitDiff(repoPath, path, commit)?.diff
            } catch (_: Exception) {
                null
            }
        }

    suspend fun listBranches(repoPath: String): GitBranchesResponse? = withContext(Dispatchers.IO) {
        api.listBranches(repoPath)
    }

    suspend fun checkoutBranch(repoPath: String, branch: String) = withContext(Dispatchers.IO) {
        api.checkoutBranch(repoPath, branch)
    }

    suspend fun fetchBranchesForProjects(projects: List<ProjectInfo>): Map<String, String> = withContext(Dispatchers.IO) {
        if (projects.isEmpty()) return@withContext emptyMap()
        coroutineScope {
            projects.map { project ->
                async {
                    try {
                        val status = api.getGitStatus(project.path)
                        if (status != null && status.branch.isNotBlank()) {
                            project.id to status.branch
                        } else {
                            null
                        }
                    } catch (_: Exception) {
                        null
                    }
                }
            }.awaitAll().filterNotNull().toMap()
        }
    }
}

package com.console.mobile.data.repo

import console.v1.MergePullRequestResponse
import console.v1.PullRequestDetail
import console.v1.PullRequestFileDiffResponse
import console.v1.PullRequestFilesResponse
import console.v1.PullRequestSummary
import console.v1.SessionPullRequestsResponse
import console.v1.UnlinkPullRequestResponse
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * Pull requests (`/api/pull-requests`). The server owns every presentation field; this fetches
 * and remembers.
 *
 * Reads are kept in memory so a screen that comes back (a list after its detail, a tab after
 * another tab) paints what it last had at once and refreshes behind it, instead of starting
 * from a spinner. Each cache is a small LRU: a pull request is read a few times, then not again.
 */
class PullRequestRepository(
    private val servers: SettingsServers,
    private val scope: CoroutineScope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate),
) {
    data class ListKey(
        val serverId: String,
        val scope: String,
        val state: String,
        val projectId: String?,
        val draft: Boolean?,
    )

    /** Every page loaded so far for one filter set, and where the next one starts (null when there is none). */
    class ListPages(
        val rows: List<PullRequestSummary>,
        val cursor: String?,
    )

    private class Lru<K, V>(
        private val max: Int,
    ) : LinkedHashMap<K, V>(16, 0.75f, true) {
        override fun removeEldestEntry(eldest: MutableMap.MutableEntry<K, V>?) = size > max
    }

    private val lists = Lru<ListKey, ListPages>(12)
    private val details = Lru<String, PullRequestDetail>(24)

    data class SessionKey(
        val serverId: String,
        val sessionId: String,
    )

    private val _sessionPullRequests =
        MutableStateFlow<Map<SessionKey, List<console.v1.LinkedPullRequest>>>(emptyMap())
    val sessionPullRequests = _sessionPullRequests.asStateFlow()

    fun linkedFor(
        serverId: String?,
        sessionId: String?,
    ): List<console.v1.LinkedPullRequest> =
        if (serverId == null || sessionId == null) {
            emptyList()
        } else {
            _sessionPullRequests.value[SessionKey(serverId, sessionId)] ?: emptyList()
        }

    /** Apply a link-change event from the bus by refetching this session's PRs. */
    fun refreshSessionPullRequests(
        serverId: String,
        sessionId: String,
    ) {
        scope.launch {
            sessionPullRequests(serverId, sessionId)
                .onSuccess { result ->
                    val key = SessionKey(serverId, sessionId)
                    _sessionPullRequests.value = _sessionPullRequests.value + (key to result.pull_requests)
                }
        }
    }

    /** Pages of changed files, keyed by PR and cursor ("" is the first page). */
    private val files = Lru<String, PullRequestFilesResponse>(48)
    private val diffs = Lru<String, PullRequestFileDiffResponse>(48)

    private fun id(
        serverId: String,
        owner: String,
        repo: String,
        number: Int,
    ) = "$serverId|$owner/$repo#$number"

    @Synchronized fun cachedList(key: ListKey): ListPages? = lists[key]

    @Synchronized fun cachedDetail(
        serverId: String,
        owner: String,
        repo: String,
        number: Int,
    ): PullRequestDetail? = details[id(serverId, owner, repo, number)]

    @Synchronized fun cachedFiles(
        serverId: String,
        owner: String,
        repo: String,
        number: Int,
        cursor: String? = null,
    ): PullRequestFilesResponse? = files["${id(serverId, owner, repo, number)}|${cursor.orEmpty()}"]

    @Synchronized fun cachedDiff(
        serverId: String,
        owner: String,
        repo: String,
        number: Int,
        path: String,
    ): PullRequestFileDiffResponse? = diffs["${id(serverId, owner, repo, number)}|$path"]

    /**
     * One page of a list. A later page ([cursor] set) is appended to what is cached, skipping rows
     * already held: search can repeat a row across a page boundary when it updates between requests.
     *
     * The first page (no [cursor]) normally keeps the pages already loaded: its fresh rows go first
     * and the cached rest stays behind them, so revisiting a filter does not drop the reader back to
     * page one. [replace] is for an explicit refresh, which starts over.
     */
    suspend fun list(
        key: ListKey,
        cursor: String? = null,
        replace: Boolean = false,
    ): Result<ListPages> =
        call {
            val page = servers.requireApi(key.serverId).listPullRequests(key.scope, key.state, key.projectId, key.draft, cursor)
            val next = page.cursor.takeIf { page.has_more && it.isNotEmpty() }

            fun rowId(p: PullRequestSummary) = Triple(p.repo_owner, p.repo_name, p.number)
            synchronized(this) {
                val cached = lists[key]
                val merged =
                    when {
                        cursor != null -> {
                            val held = cached?.rows.orEmpty()
                            val known = held.mapTo(HashSet()) { rowId(it) }
                            ListPages(held + page.pull_requests.filter { rowId(it) !in known }, next)
                        }

                        !replace && cached != null && cached.rows.size > page.pull_requests.size -> {
                            val fresh = page.pull_requests.mapTo(HashSet()) { rowId(it) }
                            ListPages(page.pull_requests + cached.rows.filter { rowId(it) !in fresh }, cached.cursor)
                        }

                        else -> {
                            ListPages(page.pull_requests, next)
                        }
                    }
                lists[key] = merged
                merged
            }
        }

    suspend fun detail(
        serverId: String,
        owner: String,
        repo: String,
        number: Int,
    ): Result<PullRequestDetail> =
        call { servers.requireApi(serverId).getPullRequest(owner, repo, number) }
            .onSuccess { synchronized(this) { details[id(serverId, owner, repo, number)] = it } }

    suspend fun files(
        serverId: String,
        owner: String,
        repo: String,
        number: Int,
        cursor: String? = null,
    ): Result<PullRequestFilesResponse> =
        call { servers.requireApi(serverId).getPullRequestFiles(owner, repo, number, cursor) }
            .onSuccess { synchronized(this) { files["${id(serverId, owner, repo, number)}|${cursor.orEmpty()}"] = it } }

    suspend fun fileDiff(
        serverId: String,
        owner: String,
        repo: String,
        number: Int,
        path: String,
    ): Result<PullRequestFileDiffResponse> =
        call { servers.requireApi(serverId).getPullRequestFileDiff(owner, repo, number, path) }
            .onSuccess { synchronized(this) { diffs["${id(serverId, owner, repo, number)}|$path"] = it } }

    suspend fun merge(
        serverId: String,
        owner: String,
        repo: String,
        number: Int,
        method: String,
        expectedHead: String,
        deleteBranch: Boolean = false,
    ): Result<MergePullRequestResponse> =
        call { servers.requireApi(serverId).mergePullRequest(owner, repo, number, method, expectedHead, deleteBranch) }
            .onSuccess {
                // A merge changes this PR and every list it appears in.
                synchronized(this) {
                    details.remove(id(serverId, owner, repo, number))
                    lists.clear()
                }
            }

    suspend fun markReady(
        serverId: String,
        owner: String,
        repo: String,
        number: Int,
    ): Result<Unit> =
        call { servers.requireApi(serverId).markPullRequestReady(owner, repo, number) }
            .onSuccess {
                synchronized(this) {
                    details.remove(id(serverId, owner, repo, number))
                    lists.clear()
                }
            }

    /** Pull requests linked to a session, with live summaries from the server. */
    suspend fun sessionPullRequests(
        serverId: String,
        sessionId: String,
    ): Result<SessionPullRequestsResponse> =
        call { servers.requireApi(serverId).getSessionPullRequests(sessionId) }
            .also { result ->
                result.onSuccess { response ->
                    val key = SessionKey(serverId, sessionId)
                    _sessionPullRequests.value = _sessionPullRequests.value + (key to response.pull_requests)
                }
            }

    /** A session's PRs fetched elsewhere, like the batch after a run ends. */
    fun setSessionPullRequests(
        serverId: String,
        sessionId: String,
        response: SessionPullRequestsResponse,
    ) {
        _sessionPullRequests.value = _sessionPullRequests.value + (SessionKey(serverId, sessionId) to response.pull_requests)
    }

    /** Unlink a session's PR; the server leaves a tombstone so branch discovery cannot re-add it. */
    suspend fun unlinkPullRequest(
        serverId: String,
        sessionId: String,
        owner: String,
        repo: String,
        number: Int,
    ): Result<UnlinkPullRequestResponse> = call { servers.requireApi(serverId).unlinkPullRequest(sessionId, owner, repo, number) }

    private suspend fun <T> call(block: suspend () -> T): Result<T> =
        withContext(Dispatchers.IO) {
            try {
                Result.success(block())
            } catch (e: kotlinx.coroutines.CancellationException) {
                throw e
            } catch (e: Exception) {
                Result.failure(e)
            }
        }
}

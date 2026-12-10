package com.console.mobile.data.repo

import console.v1.MergePullRequestResponse
import console.v1.PullRequestDetail
import console.v1.PullRequestFile
import console.v1.PullRequestFileDiffResponse
import console.v1.PullRequestFilesResponse
import console.v1.PullRequestSummary
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/**
 * Pull requests (`/api/pull-requests`). The server owns every presentation field; this fetches
 * and remembers.
 *
 * Reads are kept in memory so a screen that comes back (a list after its detail, a tab after
 * another tab) paints what it last had at once and refreshes behind it, instead of starting
 * from a spinner. Each cache is a small LRU: a pull request is read a few times, then not again.
 */
class PullRequestRepository(private val servers: SettingsServers) {
    data class ListKey(val serverId: String, val scope: String, val state: String, val projectId: String?, val draft: Boolean?)

    private class Lru<K, V>(private val max: Int) : LinkedHashMap<K, V>(16, 0.75f, true) {
        override fun removeEldestEntry(eldest: MutableMap.MutableEntry<K, V>?) = size > max
    }

    private val lists = Lru<ListKey, List<PullRequestSummary>>(12)
    private val details = Lru<String, PullRequestDetail>(24)
    /** Pages of changed files, keyed by PR and cursor ("" is the first page). */
    private val files = Lru<String, PullRequestFilesResponse>(48)
    private val diffs = Lru<String, PullRequestFileDiffResponse>(48)

    private fun id(serverId: String, owner: String, repo: String, number: Int) = "$serverId|$owner/$repo#$number"

    @Synchronized fun cachedList(key: ListKey): List<PullRequestSummary>? = lists[key]
    @Synchronized fun cachedDetail(serverId: String, owner: String, repo: String, number: Int): PullRequestDetail? = details[id(serverId, owner, repo, number)]
    @Synchronized fun cachedFiles(serverId: String, owner: String, repo: String, number: Int, cursor: String? = null): PullRequestFilesResponse? =
        files["${id(serverId, owner, repo, number)}|${cursor.orEmpty()}"]
    @Synchronized fun cachedDiff(serverId: String, owner: String, repo: String, number: Int, path: String): PullRequestFileDiffResponse? =
        diffs["${id(serverId, owner, repo, number)}|$path"]

    suspend fun list(key: ListKey): Result<List<PullRequestSummary>> =
        call { servers.requireApi(key.serverId).listPullRequests(key.scope, key.state, key.projectId, key.draft) }
            .onSuccess { synchronized(this) { lists[key] = it } }

    suspend fun detail(serverId: String, owner: String, repo: String, number: Int): Result<PullRequestDetail> =
        call { servers.requireApi(serverId).getPullRequest(owner, repo, number) }
            .onSuccess { synchronized(this) { details[id(serverId, owner, repo, number)] = it } }

    suspend fun files(serverId: String, owner: String, repo: String, number: Int, cursor: String? = null): Result<PullRequestFilesResponse> =
        call { servers.requireApi(serverId).getPullRequestFiles(owner, repo, number, cursor) }
            .onSuccess { synchronized(this) { files["${id(serverId, owner, repo, number)}|${cursor.orEmpty()}"] = it } }

    suspend fun fileDiff(serverId: String, owner: String, repo: String, number: Int, path: String): Result<PullRequestFileDiffResponse> =
        call { servers.requireApi(serverId).getPullRequestFileDiff(owner, repo, number, path) }
            .onSuccess { synchronized(this) { diffs["${id(serverId, owner, repo, number)}|$path"] = it } }

    suspend fun merge(serverId: String, owner: String, repo: String, number: Int, method: String, expectedHead: String): Result<MergePullRequestResponse> =
        call { servers.requireApi(serverId).mergePullRequest(owner, repo, number, method, expectedHead) }
            .onSuccess {
                // A merge changes this PR and every list it appears in.
                synchronized(this) {
                    details.remove(id(serverId, owner, repo, number))
                    lists.clear()
                }
            }

    private suspend fun <T> call(block: suspend () -> T): Result<T> = withContext(Dispatchers.IO) {
        try {
            Result.success(block())
        } catch (e: kotlinx.coroutines.CancellationException) {
            throw e
        } catch (e: Exception) {
            Result.failure(e)
        }
    }
}

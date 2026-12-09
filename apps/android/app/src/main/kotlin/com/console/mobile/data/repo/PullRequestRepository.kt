package com.console.mobile.data.repo

import console.v1.MergePullRequestResponse
import console.v1.PullRequestDetail
import console.v1.PullRequestFile
import console.v1.PullRequestFileDiffResponse
import console.v1.PullRequestSummary
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** Pull requests (`/api/pull-requests`). The server owns every presentation field; this only fetches. */
class PullRequestRepository(private val servers: SettingsServers) {
    suspend fun list(serverId: String, scope: String, state: String, projectId: String?, draft: Boolean?): Result<List<PullRequestSummary>> =
        call { servers.requireApi(serverId).listPullRequests(scope, state, projectId, draft) }

    suspend fun detail(serverId: String, owner: String, repo: String, number: Int): Result<PullRequestDetail> =
        call { servers.requireApi(serverId).getPullRequest(owner, repo, number) }

    suspend fun files(serverId: String, owner: String, repo: String, number: Int): Result<List<PullRequestFile>> =
        call { servers.requireApi(serverId).getPullRequestFiles(owner, repo, number) }

    suspend fun fileDiff(serverId: String, owner: String, repo: String, number: Int, path: String): Result<PullRequestFileDiffResponse> =
        call { servers.requireApi(serverId).getPullRequestFileDiff(owner, repo, number, path) }

    suspend fun merge(serverId: String, owner: String, repo: String, number: Int, method: String, expectedHead: String): Result<MergePullRequestResponse> =
        call { servers.requireApi(serverId).mergePullRequest(owner, repo, number, method, expectedHead) }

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

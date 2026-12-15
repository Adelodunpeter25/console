package com.console.mobile.data.repo

import com.console.mobile.data.store.FsStateHolder
import console.v1.FileSearchResult
import console.v1.FsBrowseResult
import console.v1.FsFileContent
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.withContext

/**
 * A server's filesystem, browsed through that server. Every call names the
 * server (or the chat whose server it is), and caches are kept per server so
 * the same path on two servers never shares a cache entry.
 */
class FsRepository(
    private val servers: SettingsServers,
    private val router: ChatServerRouter,
    private val fsState: FsStateHolder,
    private val scope: CoroutineScope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate),
) {
    suspend fun browseDirectory(
        serverId: String,
        path: String?,
        showHidden: Boolean = false,
    ): FsBrowseResult =
        withContext(Dispatchers.IO) {
            val api = servers.requireApi(serverId)
            fsState.patch(serverId) { it.copy(browsing = true, error = null) }
            try {
                val res = api.getFsBrowse(path, showHidden)
                fsState.patch(serverId) {
                    it.copy(
                        browsePath = res.current_path,
                        browseEntries = res.entries,
                        browsing = false,
                    )
                }
                res
            } catch (e: Exception) {
                fsState.patch(serverId) { it.copy(browsing = false, error = e.message ?: "Failed to browse") }
                throw e
            }
        }

    suspend fun getDirectoryTree(
        serverId: String,
        path: String?,
    ): String =
        withContext(Dispatchers.IO) {
            val res = servers.requireApi(serverId).getFsTree(path)
            val key = path ?: ""
            fsState.patch(serverId) { it.copy(treesByPath = it.treesByPath + (key to res.tree_formatted)) }
            res.tree_formatted
        }

    suspend fun readFile(
        serverId: String,
        path: String,
    ): FsFileContent =
        withContext(Dispatchers.IO) {
            // Preview content is never served from a cache: the agent or another
            // device may have rewritten the file since it was last opened.
            val file = servers.requireApi(serverId).readFile(path)
            fsState.patch(serverId) { it.copy(fileContentsByPath = it.fileContentsByPath + (path to file.content)) }
            file
        }

    /** A file of a chat, read from the server that chat lives on. */
    suspend fun readFileRaw(
        serverId: String,
        path: String,
    ): ByteArray =
        withContext(Dispatchers.IO) {
            servers.requireApi(serverId).readFileRaw(path)
        }

    /**
     * The same, naming the chat. Waits briefly for the owning server to be
     * listed first: a chat restored before its server list arrives must not
     * fail its images outright.
     */
    suspend fun readFileRawForChat(
        sessionId: String,
        path: String,
    ): ByteArray =
        withContext(Dispatchers.IO) {
            val api = router.awaitApiFor(sessionId) ?: throw com.console.mobile.data.api.ApiException("No server is saved for this chat yet.")
            api.readFileRaw(path)
        }

    suspend fun deleteFile(
        serverId: String,
        path: String,
    ) = withContext(Dispatchers.IO) {
        val api = servers.requireApi(serverId)
        fsState.markBusy(serverId, path)
        try {
            api.deleteFile(path)
            fsState.invalidateFile(serverId, path)
        } finally {
            fsState.clearBusy(serverId, path)
        }
    }

    suspend fun createDirectory(
        serverId: String,
        path: String,
    ) = withContext(Dispatchers.IO) {
        val api = servers.requireApi(serverId)
        fsState.markBusy(serverId, path)
        try {
            api.createDir(path)
        } finally {
            fsState.clearBusy(serverId, path)
        }
    }

    suspend fun deleteDirectory(
        serverId: String,
        path: String,
    ) = withContext(Dispatchers.IO) {
        val api = servers.requireApi(serverId)
        fsState.markBusy(serverId, path)
        try {
            api.deleteDir(path)
            fsState.patch(serverId) { s ->
                s.copy(treesByPath = s.treesByPath.filterKeys { k -> k != path && !k.startsWith("$path/") })
            }
        } finally {
            fsState.clearBusy(serverId, path)
        }
    }

    suspend fun searchFiles(
        serverId: String,
        root: String,
        query: String,
        limit: Int = 20,
        includeDirs: Boolean = false,
    ): List<FileSearchResult> =
        withContext(Dispatchers.IO) {
            if (query.isBlank()) return@withContext emptyList()
            try {
                servers.requireApi(serverId).searchFiles(root, query.trim(), limit, includeDirs)
            } catch (_: Exception) {
                emptyList()
            }
        }
}

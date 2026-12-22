package com.console.mobile.data.repo

import com.console.mobile.data.api.ServerConnection
import com.console.mobile.data.store.FsStateHolder
import com.squareup.moshi.Moshi
import com.squareup.wire.WireJsonAdapterFactory
import console.v1.FileSearchResult
import console.v1.FsBrowseResult
import console.v1.FsChangeEvent
import console.v1.FsFileContent
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.callbackFlow
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import okhttp3.Call
import okhttp3.HttpUrl.Companion.toHttpUrl
import okhttp3.OkHttpClient
import okhttp3.Request
import java.io.BufferedReader
import java.io.File
import java.io.InputStreamReader
import java.util.concurrent.atomic.AtomicReference

/**
 * A server's filesystem, browsed through that server. Every call names the
 * server (or the chat whose server it is), and caches are kept per server so
 * the same path on two servers never shares a cache entry.
 */
class FsRepository(
    private val servers: SettingsServers,
    private val router: ChatServerRouter,
    private val fsState: FsStateHolder,
    private val httpClient: OkHttpClient,
    private val scope: CoroutineScope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate),
) {
    private val fsChangeAdapter =
        Moshi
            .Builder()
            .add(WireJsonAdapterFactory())
            .build()
            .adapter(FsChangeEvent::class.java)

    /**
     * Live filesystem changes for a project root. The server debounces its
     * watcher, so one event means "relist now"; the Files screen uses this to
     * keep its tree current after deletes and agent edits without a manual pull.
     */
    fun watch(
        serverId: String,
        path: String,
    ): Flow<FsChangeEvent> {
        val connection =
            servers.connection(serverId)
                ?: throw com.console.mobile.data.api
                    .ApiException("No server is saved for this project yet.")
        val url =
            connection
                .baseUrl()
                .trimEnd('/')
                .toHttpUrl()
                .newBuilder()
                .addEncodedPathSegments("api/fs/watch")
                .addQueryParameter("path", path)
                .build()
        return reconnectSse(connection, url)
    }

    private fun reconnectSse(
        connection: ServerConnection,
        url: okhttp3.HttpUrl,
    ): Flow<FsChangeEvent> =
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
                        connection.authToken()?.let {
                            request.addHeader("Authorization", "Bearer $it")
                        }
                        val call = httpClient.newCall(request.build())
                        active.set(call)
                        try {
                            call.execute().use { response ->
                                if (!response.isSuccessful) return@use
                                backoff = 1_000L
                                val reader =
                                    BufferedReader(
                                        InputStreamReader(
                                            response.body?.byteStream() ?: return@use,
                                            Charsets.UTF_8,
                                        ),
                                    )
                                var line: String?
                                while (reader.readLine().also { line = it } != null) {
                                    val l = line?.trim() ?: continue
                                    if (!l.startsWith("data:")) continue
                                    val raw = l.substring(5).trim()
                                    if (raw.isEmpty()) continue
                                    runCatching { fsChangeAdapter.fromJson(raw) }
                                        .getOrNull()
                                        ?.let { trySend(it) }
                                }
                            }
                        } catch (_: CancellationException) {
                            return@launch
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
            val api =
                router.awaitApiFor(sessionId) ?: throw com.console.mobile.data.api
                    .ApiException("No server is saved for this chat yet.")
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

    /** One file, streamed into [target], for saving into the device's Downloads folder. */
    suspend fun downloadFile(
        serverId: String,
        path: String,
        target: File,
    ) = withContext(Dispatchers.IO) {
        servers.requireApi(serverId).downloadFile(path, target)
    }

    /** [readFileRaw] streamed into [target], for files too large to hold in memory. */
    suspend fun readFileRawTo(
        serverId: String,
        path: String,
        target: File,
    ) = withContext(Dispatchers.IO) {
        servers.requireApi(serverId).readFileRawTo(path, target)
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

package com.console.mobile.data.local

import android.content.Context
import com.console.mobile.data.api.ConsoleJson
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.asCoroutineDispatcher
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.serialization.Serializable
import java.io.File
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.Executors

/** Composer text the server has not confirmed yet. */
@Serializable
data class LocalDraft(
    val text: String,
    val updatedAt: Long,
    /** The server the chat lives on, so removing that server drops the draft too. */
    val serverId: String = "",
    /** Set for a prompt that was sent without an answer: sending it again must carry the same id. */
    val clientMessageId: String? = null,
)

/** A server reply kept as it came. */
class SavedReply(
    val contentType: String,
    val bytes: ByteArray,
)

/** One server's lists as last received; null for a list never saved. */
class SavedLists(
    val sessions: String?,
    val projects: String?,
)

/**
 * The last chat lists, the last opened chats and unsynced drafts, so the app
 * has something to show before (or without) the network. Everything lives in
 * the no-backup directory: chats must not end up in a device backup.
 *
 * All file work runs on one thread, so a delete never loses to a save that was
 * asked for before it.
 */
class SavedCopies(
    context: Context,
    /** False while copies are turned off: nothing is written to or read from disk. */
    private val keepCopies: () -> Boolean = { true },
    /** The same for the chat and project lists. */
    private val keepLists: () -> Boolean = keepCopies,
) {
    private val root = File(context.noBackupFilesDir, "saved")
    private val drafts = File(root, "drafts")
    private val files = Executors.newSingleThreadExecutor().asCoroutineDispatcher()
    private val scope = CoroutineScope(SupervisorJob() + files)

    /** Chats opened this session, keyed by server and session id. Kept either
     *  way so reopening a chat still downloads only what changed; only the
     *  copy on disk waits for [keepCopies]. Least recently saved is dropped
     *  past the same limits as the files. */
    private val memoryChats = ConcurrentHashMap<Pair<String, String>, SavedReply>()
    private val memoryOrder = ArrayDeque<Pair<String, String>>()

    private fun name(id: String): String = id.replace(Regex("[^A-Za-z0-9_-]"), "_")

    private fun serverDir(serverId: String) = File(root, "server-" + name(serverId))

    private fun chatsDir(serverId: String) = File(serverDir(serverId), "chats")

    private fun chatFiles(
        serverId: String,
        sessionId: String,
    ) = listOf(PROTO, JSON).map { File(chatsDir(serverId), name(sessionId) + it) }

    fun saveSessionList(
        serverId: String,
        raw: String,
    ) {
        if (!keepLists()) return
        inBackground { write(File(serverDir(serverId), "sessions.json"), raw.toByteArray()) }
    }

    fun saveProjects(
        serverId: String,
        raw: String,
    ) {
        if (!keepLists()) return
        inBackground { write(File(serverDir(serverId), "projects.json"), raw.toByteArray()) }
    }

    suspend fun readLists(serverId: String): SavedLists =
        withContext(files) {
            if (!keepLists()) return@withContext SavedLists(null, null)
            SavedLists(
                sessions = read(File(serverDir(serverId), "sessions.json"))?.toString(Charsets.UTF_8),
                projects = read(File(serverDir(serverId), "projects.json"))?.toString(Charsets.UTF_8),
            )
        }

    fun saveChat(
        serverId: String,
        sessionId: String,
        contentType: String,
        bytes: ByteArray,
    ) {
        if (bytes.size > MAX_CHAT_BYTES) {
            forgetMemoryChat(serverId, sessionId)
            if (!keepCopies()) return
            inBackground {
                val (proto, json) = chatFiles(serverId, sessionId)
                proto.delete()
                json.delete()
            }
            return
        }
        rememberChat(serverId, sessionId, SavedReply(contentType, bytes))
        if (!keepCopies()) return
        inBackground {
            val (proto, json) = chatFiles(serverId, sessionId)
            val isProto = contentType.startsWith(PROTO_TYPE)
            write(if (isProto) proto else json, bytes)
            if (isProto) json.delete() else proto.delete()
            trimChats()
        }
    }

    suspend fun readChat(
        serverId: String,
        sessionId: String,
    ): SavedReply? {
        memoryChats[serverId to sessionId]?.let { return it }
        if (!keepCopies()) return null
        return withContext(files) {
            val file = chatFiles(serverId, sessionId).firstOrNull { it.exists() } ?: return@withContext null
            val bytes = read(file) ?: return@withContext null
            // Trimming drops the chats not opened for longest.
            file.setLastModified(System.currentTimeMillis())
            val reply = SavedReply(if (file.name.endsWith(PROTO)) PROTO_TYPE else "application/json", bytes)
            rememberChat(serverId, sessionId, reply)
            reply
        }
    }

    /** A chat is gone for good: its copy and draft go with it. */
    fun forgetChat(sessionId: String) {
        memoryChats.keys.removeIf { it.second == sessionId }
        synchronized(memoryOrder) { memoryOrder.removeAll { it.second == sessionId } }
        inBackground {
            root.listFiles().orEmpty().filter { it.name.startsWith("server-") }.forEach { dir ->
                File(dir, "chats/" + name(sessionId) + PROTO).delete()
                File(dir, "chats/" + name(sessionId) + JSON).delete()
            }
            draftFile(sessionId).delete()
        }
    }

    fun forgetServer(serverId: String) {
        memoryChats.keys.removeIf { it.first == serverId }
        synchronized(memoryOrder) { memoryOrder.removeAll { it.first == serverId } }
        inBackground {
            serverDir(serverId).deleteRecursively()
            drafts.listFiles().orEmpty().forEach { if (readDraftFile(it)?.serverId == serverId) it.delete() }
        }
    }

    fun clear() {
        memoryChats.clear()
        synchronized(memoryOrder) { memoryOrder.clear() }
        inBackground { root.deleteRecursively() }
    }

    /** Copies were just turned off: drop every saved list and chat from disk.
     *  Drafts stay, and what is in memory stays for this session's delta. */
    fun clearCopies() =
        inBackground {
            root.listFiles().orEmpty().filter { it.name.startsWith("server-") }.forEach { dir ->
                dir.deleteRecursively()
            }
        }

    private fun rememberChat(
        serverId: String,
        sessionId: String,
        reply: SavedReply,
    ) {
        val key = serverId to sessionId
        memoryChats[key] = reply
        synchronized(memoryOrder) {
            memoryOrder.remove(key)
            memoryOrder.addLast(key)
            var total = memoryChats.values.sumOf { it.bytes.size.toLong() }
            while (memoryOrder.size > MAX_CHATS || total > MAX_TOTAL_BYTES) {
                val oldest = memoryOrder.removeFirst()
                total -= memoryChats.remove(oldest)?.bytes?.size?.toLong() ?: 0L
            }
        }
    }

    private fun forgetMemoryChat(
        serverId: String,
        sessionId: String,
    ) {
        val key = serverId to sessionId
        memoryChats.remove(key)
        synchronized(memoryOrder) { memoryOrder.remove(key) }
    }

    fun saveDraft(
        key: String,
        draft: LocalDraft,
    ) = inBackground { write(draftFile(key), ConsoleJson.encodeToString(LocalDraft.serializer(), draft).toByteArray()) }

    suspend fun readDraft(key: String): LocalDraft? = withContext(files) { readDraftFile(draftFile(key)) }

    fun removeDraft(key: String) = inBackground { draftFile(key).delete() }

    private fun draftFile(key: String) = File(drafts, name(key) + JSON)

    private fun readDraftFile(file: File): LocalDraft? =
        read(file)?.let {
            runCatching { ConsoleJson.decodeFromString(LocalDraft.serializer(), it.toString(Charsets.UTF_8)) }.getOrNull()
        }

    private fun trimChats() {
        val newestFirst =
            root
                .listFiles()
                .orEmpty()
                .flatMap { File(it, "chats").listFiles().orEmpty().toList() }
                .sortedByDescending { it.lastModified() }
        var total = 0L
        newestFirst.forEachIndexed { index, file ->
            total += file.length()
            if (index >= MAX_CHATS || total > MAX_TOTAL_BYTES) file.delete()
        }
    }

    private fun read(file: File): ByteArray? = runCatching { if (file.exists()) file.readBytes() else null }.getOrNull()

    /** A crash mid-write must leave the previous copy, so the new one is renamed into place. */
    private fun write(
        file: File,
        bytes: ByteArray,
    ) {
        file.parentFile?.mkdirs()
        val temp = File(file.path + ".tmp")
        temp.writeBytes(bytes)
        if (!temp.renameTo(file)) temp.delete()
    }

    private fun inBackground(work: () -> Unit) {
        scope.launch {
            try {
                work()
            } catch (e: Exception) {
                android.util.Log.w("SavedCopies", "Saved copy not updated", e)
            }
        }
    }

    private companion object {
        const val PROTO_TYPE = "application/x-protobuf"
        const val PROTO = ".pb"
        const val JSON = ".json"
        const val MAX_CHATS = 20
        const val MAX_CHAT_BYTES = 8 * 1024 * 1024
        const val MAX_TOTAL_BYTES = 50L * 1024 * 1024
    }
}

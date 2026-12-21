package com.console.mobile.data.local

import android.content.Context
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.io.File

private const val MAX_BYTES = 100L * 1024 * 1024

/**
 * Chat images on disk. An image is named by the hash of its bytes, so a copy
 * never goes stale. Kept by server and hash rather than in OkHttp's cache: that
 * one is keyed by address, and a tunnelled server's local port is new on every
 * launch.
 */
class SessionImageCache(
    context: Context,
) {
    private val root = File(context.cacheDir, "session_images")

    private fun name(id: String): String = id.replace(Regex("[^A-Za-z0-9_-]"), "_")

    private fun file(
        serverId: String,
        ref: String,
    ) = File(File(root, name(serverId)), name(ref))

    suspend fun read(
        serverId: String,
        ref: String,
    ): ByteArray? =
        withContext(Dispatchers.IO) {
            val file = file(serverId, ref)
            runCatching {
                if (!file.exists()) return@runCatching null
                file.setLastModified(System.currentTimeMillis())
                file.readBytes().takeIf { it.isNotEmpty() }
            }.getOrNull()
        }

    suspend fun write(
        serverId: String,
        ref: String,
        bytes: ByteArray,
    ) = withContext(Dispatchers.IO) {
        runCatching {
            val file = file(serverId, ref)
            file.parentFile?.mkdirs()
            val temp = File(file.path + "." + System.nanoTime() + ".tmp")
            temp.writeBytes(bytes)
            if (!temp.renameTo(file)) temp.delete()
            trim()
        }
        Unit
    }

    private fun trim() {
        var total = 0L
        root
            .walkTopDown()
            .filter { it.isFile }
            .toList()
            .sortedByDescending { it.lastModified() }
            .forEach { file ->
                total += file.length()
                if (total > MAX_BYTES) file.delete()
            }
    }

    /** Blocking; call off the main thread. */
    fun forgetServer(serverId: String) {
        File(root, name(serverId)).deleteRecursively()
    }

    /** Blocking; call off the main thread. */
    fun clear() {
        root.deleteRecursively()
    }
}

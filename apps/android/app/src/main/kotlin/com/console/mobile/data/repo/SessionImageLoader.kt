package com.console.mobile.data.repo

import com.console.mobile.AppContainer
import com.console.mobile.ui.components.attachmentBytes
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock

private const val REF_PREFIX = "ref:"
private const val MAX_CACHED_IMAGES = 32

/**
 * Session attachment bytes are fetched only when a transcript image is shown.
 * Refs are content-addressed, so the cache is safe to share across sessions and
 * survives recomposition/scrollback within the process.
 */
object SessionImageLoader {
    private val mutex = Mutex()
    private val cache = object : LinkedHashMap<String, ByteArray>(MAX_CACHED_IMAGES, 0.75f, true) {
        override fun removeEldestEntry(eldest: MutableMap.MutableEntry<String, ByteArray>?): Boolean =
            size > MAX_CACHED_IMAGES
    }

    fun refOf(data: String): String? = data.takeIf { it.startsWith(REF_PREFIX) }?.removePrefix(REF_PREFIX)

    suspend fun load(sessionId: String, data: String): ByteArray? {
        val ref = refOf(data)
        if (ref == null) return attachmentBytes(data)
        mutex.withLock { cache[ref] }?.let { return it }
        val bytes = try {
            AppContainer.chatServerRouter.apiFor(sessionId).getSessionImage(sessionId, ref)
        } catch (e: Exception) {
            android.util.Log.w("SessionImageLoader", "load image $ref failed", e)
            return null
        }
        mutex.withLock { cache[ref] = bytes }
        return bytes
    }
}

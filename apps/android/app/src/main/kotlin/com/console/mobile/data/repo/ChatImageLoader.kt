package com.console.mobile.data.repo

import android.graphics.BitmapFactory
import android.util.Base64
import com.console.mobile.AppContainer
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext

private const val REF_PREFIX = "ref:"
private const val MAX_CACHED_IMAGES = 32
private const val MAX_CACHED_BYTES = 24L * 1024 * 1024
private const val MAX_REMEMBERED_SIZES = 512
private const val SAMPLE_BYTES = 64
private const val SAMPLES = 8

/**
 * Chat image bytes, shared across recomposition and scrollback. Keys are
 * stable, so Coil also keeps one decoded bitmap per image instead of one per
 * downloaded byte array.
 */
object ChatImageLoader {
    private val mutex = Mutex()

    // Evicted only in `cached`, so `cachedBytes` stays in step with the map.
    private val cache = LinkedHashMap<String, ByteArray>(MAX_CACHED_IMAGES, 0.75f, true)
    private val inFlight = HashMap<String, CompletableDeferred<ByteArray?>>()

    // Pixel size of every image seen, kept after its bytes leave the cache above.
    // Rows reserve this size up front so a late-loading image never shifts the
    // rows around it or the saved scroll position.
    private val sizes =
        object : LinkedHashMap<String, Pair<Int, Int>>(64, 0.75f, true) {
            override fun removeEldestEntry(eldest: MutableMap.MutableEntry<String, Pair<Int, Int>>?): Boolean = size > MAX_REMEMBERED_SIZES
        }

    fun sizeOf(key: String): Pair<Int, Int>? = synchronized(sizes) { sizes[key] }

    fun rememberSize(
        key: String,
        width: Int,
        height: Int,
    ) {
        if (width <= 0 || height <= 0) return
        synchronized(sizes) { sizes[key] = width to height }
    }

    private fun recordSize(
        key: String,
        bytes: ByteArray,
    ) {
        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
        rememberSize(key, bounds.outWidth, bounds.outHeight)
    }

    private var cachedBytes = 0L

    fun refOf(data: String): String? = data.takeIf { it.startsWith(REF_PREFIX) }?.removePrefix(REF_PREFIX)

    fun attachmentKey(
        sessionId: String,
        data: String,
    ): String {
        val ref = refOf(data)
        return if (ref != null) "session-ref:$ref" else inlineKey(data)
    }

    fun workspaceKey(
        sessionId: String?,
        path: String,
    ): String = "workspace:${sessionId ?: AppContainer.settingsServers.defaultId().orEmpty()}:$path"

    fun inlineKey(data: String): String = payloadKey("inline", data)

    suspend fun loadAttachment(
        sessionId: String,
        data: String,
    ): ByteArray? {
        val ref = refOf(data)
        return if (ref != null) {
            cached("session-ref:$ref") {
                AppContainer.chatServerRouter.apiFor(sessionId).getSessionImage(sessionId, ref)
            }
        } else {
            loadInline(data)
        }
    }

    suspend fun loadInline(data: String): ByteArray? =
        cached(inlineKey(data)) {
            Base64.decode(data, Base64.DEFAULT).takeIf { it.isNotEmpty() }
        }

    fun dataUriKey(uri: String): String = payloadKey("data-uri", uri.substringAfter(',', ""))

    suspend fun loadDataUri(uri: String): ByteArray? {
        val payload = uri.substringAfter(',', "")
        if (payload.isEmpty() || !uri.substringBefore(',').contains(";base64", ignoreCase = true)) {
            return null
        }
        return cached(dataUriKey(uri)) {
            Base64.decode(payload, Base64.DEFAULT).takeIf { it.isNotEmpty() }
        }
    }

    suspend fun loadWorkspace(
        sessionId: String?,
        path: String,
    ): ByteArray? =
        cached(workspaceKey(sessionId, path)) {
            if (sessionId != null) {
                AppContainer.fsRepository.readFileRawForChat(sessionId, path)
            } else {
                AppContainer.fsRepository.readFileRaw(AppContainer.settingsServers.defaultId().orEmpty(), path)
            }
        }

    private suspend fun cached(
        key: String,
        load: suspend () -> ByteArray?,
    ): ByteArray? {
        val mine = CompletableDeferred<ByteArray?>()
        var hit: ByteArray? = null
        var waiter: CompletableDeferred<ByteArray?>? = null
        mutex.withLock {
            val cachedHit = cache[key]
            if (cachedHit != null) {
                hit = cachedHit
            } else {
                val existing = inFlight[key]
                if (existing != null) waiter = existing else inFlight[key] = mine
            }
        }
        hit?.let { return it }
        waiter?.let { return it.await() }

        val bytes =
            try {
                withContext(Dispatchers.IO + NonCancellable) { load()?.also { recordSize(key, it) } }
            } catch (e: Exception) {
                android.util.Log.w("ChatImageLoader", "load image $key failed", e)
                null
            }
        mutex.withLock {
            if (inFlight[key] === mine) inFlight.remove(key)
            if (bytes != null && !cache.containsKey(key)) {
                cache[key] = bytes
                cachedBytes += bytes.size
                while ((cachedBytes > MAX_CACHED_BYTES || cache.size > MAX_CACHED_IMAGES) && cache.size > 1) {
                    val eldest = cache.entries.first()
                    cachedBytes -= eldest.value.size
                    cache.remove(eldest.key)
                }
            }
        }
        mine.complete(bytes)
        return bytes
    }

    /** A fixed number of samples keeps cache keys cheap for large base64 strings. */
    private fun payloadKey(
        kind: String,
        data: String,
    ): String {
        var hash = 17L

        fun mix(value: Int) {
            hash = hash * 31 + value
        }
        mix(kind.hashCode())
        mix(data.length)
        val span = data.length - SAMPLE_BYTES
        val stride = if (span <= 0) 0 else maxOf(1, span / (SAMPLES - 1))
        for (sample in 0 until SAMPLES) {
            val start = if (span <= 0) 0 else minOf(span, sample * stride)
            val end = minOf(data.length, start + SAMPLE_BYTES)
            for (index in start until end) mix(data[index].code)
        }
        return "$kind:${java.lang.Long.toHexString(hash)}"
    }
}

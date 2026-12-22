package com.console.mobile.data.repo

import android.graphics.BitmapFactory
import android.util.Base64
import com.console.mobile.AppContainer
import com.console.mobile.data.api.ApiException
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock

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

    // Loads run here, never in a caller's scope: a chat row scrolling away
    // cancels the row's produceState, and that must not cancel the fetch or
    // the row comes back as a permanent failure.
    private val loaderScope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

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
        return if (ref != null) sessionRefKey(ref) else inlineKey(data)
    }

    fun sessionRefKey(ref: String): String = "session-ref:$ref"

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
            loadSessionRef(sessionId, ref)
        } else {
            loadInline(data)
        }
    }

    suspend fun loadSessionRef(
        sessionId: String,
        ref: String,
        forceRefresh: Boolean = false,
    ): ByteArray? =
        cached(sessionRefKey(ref), forceRefresh) {
            val serverId = AppContainer.chatServerRouter.awaitServerId(sessionId)
            val saved = if (serverId != null && !forceRefresh) AppContainer.sessionImageCache.read(serverId, ref) else null
            if (saved != null) {
                saved
            } else {
                val api =
                    AppContainer.chatServerRouter.awaitApiFor(sessionId)
                        ?: throw ApiException("No server is saved for this chat yet.")
                val bytes = api.getSessionImage(sessionId, ref)
                if (serverId != null) AppContainer.sessionImageCache.write(serverId, ref, bytes)
                bytes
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
        forceRefresh: Boolean = false,
    ): ByteArray? =
        cached(workspaceKey(sessionId, path), forceRefresh) {
            if (sessionId != null) {
                AppContainer.fsRepository.readFileRawForChat(sessionId, path)
            } else {
                AppContainer.fsRepository.readFileRaw(AppContainer.settingsServers.defaultId().orEmpty(), path)
            }
        }

    private suspend fun cached(
        key: String,
        forceRefresh: Boolean = false,
        load: suspend () -> ByteArray?,
    ): ByteArray? {
        val mine = CompletableDeferred<ByteArray?>()
        var hit: ByteArray? = null
        var waiter: CompletableDeferred<ByteArray?>? = null
        mutex.withLock {
            val cachedHit = cache[key]
            if (cachedHit != null && !forceRefresh) {
                hit = cachedHit
            } else {
                val existing = inFlight[key]
                if (existing != null) waiter = existing else inFlight[key] = mine
            }
        }
        hit?.let { return it }
        waiter?.let { return it.await() }

        // Runs in loaderScope even when the caller launched this from a
        // produceState that a scroll just cancelled: awaiting the deferred
        // below then only abandons this wait, never the fetch itself.
        loaderScope.launch {
            val bytes =
                try {
                    load()?.also { recordSize(key, it) }
                } catch (e: CancellationException) {
                    // loaderScope is never cancelled, so this is a load that
                    // reported cancellation itself; complete as failed rather
                    // than leaking the in-flight entry forever.
                    android.util.Log.w("ChatImageLoader", "load image $key cancelled", e)
                    null
                } catch (e: Exception) {
                    android.util.Log.w("ChatImageLoader", "load image $key failed", e)
                    null
                }
            mutex.withLock {
                if (inFlight[key] === mine) inFlight.remove(key)
                if (bytes != null) {
                    val evicted = cache.put(key, bytes)
                    cachedBytes += bytes.size - (evicted?.size ?: 0)
                    while ((cachedBytes > MAX_CACHED_BYTES || cache.size > MAX_CACHED_IMAGES) && cache.size > 1) {
                        val eldest = cache.entries.first()
                        if (eldest.key == key) break
                        cachedBytes -= eldest.value.size
                        cache.remove(eldest.key)
                    }
                }
            }
            mine.complete(bytes)
        }
        return mine.await()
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

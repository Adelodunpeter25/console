package com.console.mobile.data.api

import com.console.mobile.core.realtime.ServerSignals
import com.squareup.moshi.JsonAdapter
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.KSerializer
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.intOrNull
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import okio.buffer
import java.io.IOException

/** How far a background job on the server is; [percent] is null when it cannot say. */
data class JobProgress(
    val percent: Int?,
    val message: String,
)

private const val JOB_RECHECK_MIN_MS = 2_000L
private const val JOB_RECHECK_MAX_MS = 15_000L
private const val JOB_UNREACHABLE_MS = 10 * 60_000L

class HttpTransport(
    private val callClient: OkHttpClient,
    /**
     * For bodies whose size depends on the content (files, uploads, chat pages,
     * lists): it gives up when bytes stop moving, never because a slow
     * connection needs longer than the cap small calls get.
     */
    private val transferClient: OkHttpClient = callClient,
    private val json: Json = ConsoleJson,
    private val baseUrl: () -> String,
    private val authToken: () -> String?,
) {
    private val jsonMedia = "application/json; charset=utf-8".toMediaType()

    fun url(
        path: String,
        params: Map<String, String?> = emptyMap(),
    ): String {
        val root = baseUrl().trim().trimEnd('/')
        val base =
            "$root$path".toHttpUrlOrNull()
                ?: throw ApiException("Invalid backend URL: $root$path")
        val builder = base.newBuilder()
        for ((k, v) in params) {
            if (v != null) builder.addQueryParameter(k, v)
        }
        return builder.build().toString()
    }

    /**
     * Absolute URL for `GET /api/fs/file/media` with the session token in the
     * query string — players (VideoView/ExoPlayer) cannot attach the
     * Authorization header, so the token rides the URL the server accepts.
     * Never log the result.
     */
    fun mediaUrl(path: String): String {
        val token = authToken()?.takeIf { it.isNotBlank() }
        return url("/api/fs/file/media", mapOf("path" to path, "token" to token))
    }

    /**
     * Absolute URL for `GET /api/fs/file/html` with the session token in the
     * query string so sandboxed WebViews can load it without custom headers.
     */
    fun htmlUrl(
        path: String,
        theme: String = "dark",
    ): String {
        val token = authToken()?.takeIf { it.isNotBlank() }
        return url("/api/fs/file/html", mapOf("path" to path, "theme" to theme, "token" to token))
    }

    fun <T> encodeBody(
        serializer: KSerializer<T>,
        value: T,
    ): String = json.encodeToString(serializer, value)

    private fun requestBuilder(url: String): Request.Builder {
        val b = Request.Builder().url(url).addHeader("Accept", "application/json")
        val token = authToken()
        if (!token.isNullOrBlank()) b.addHeader("Authorization", "Bearer $token")
        return b
    }

    private suspend fun execute(
        request: Request,
        client: OkHttpClient = callClient,
    ): String =
        withContext(Dispatchers.IO) {
            client.newCall(request).execute().use { res ->
                val raw =
                    try {
                        res.body?.string().orEmpty()
                    } catch (_: Exception) {
                        ""
                    }
                if (!res.isSuccessful) {
                    throw ApiException(
                        extractError(raw) ?: "Request failed with status ${res.code}",
                        code = res.code.toString(),
                        reason = extractReason(raw),
                    )
                }
                raw
            }
        }

    /** GET that returns the response body as raw bytes (image/SVG preview). */
    suspend fun getBytes(
        path: String,
        params: Map<String, String?> = emptyMap(),
    ): ByteArray =
        withContext(Dispatchers.IO) {
            transferClient.newCall(requestBuilder(url(path, params)).get().build()).execute().use { res ->
                requireSuccess(res)
                res.body?.bytes() ?: ByteArray(0)
            }
        }

    /** GET straight into [target], so a large file is never held in memory. */
    suspend fun getToFile(
        path: String,
        params: Map<String, String?>,
        target: java.io.File,
    ) {
        withContext(Dispatchers.IO) {
            try {
                transferClient.newCall(requestBuilder(url(path, params)).get().build()).execute().use { res ->
                    requireSuccess(res)
                    target.outputStream().use { out -> res.body?.byteStream()?.use { it.copyTo(out) } }
                }
            } catch (e: Exception) {
                target.delete()
                throw e
            }
        }
    }

    private fun requireSuccess(res: okhttp3.Response) {
        if (res.isSuccessful) return
        val raw =
            try {
                res.body?.string().orEmpty()
            } catch (_: Exception) {
                ""
            }
        throw ApiException(extractError(raw) ?: "Request failed with status ${res.code}", code = res.code.toString())
    }

    private fun extractReason(raw: String): String? =
        runCatching { ((json.parseToJsonElement(raw) as? JsonObject)?.get("code") as? JsonPrimitive)?.contentOrNull }.getOrNull()

    private fun extractError(raw: String): String? {
        if (raw.isBlank()) return null
        return try {
            val el = json.parseToJsonElement(raw)
            ((el as? JsonObject)?.get("error") as? JsonPrimitive)?.contentOrNull
                ?: raw.take(300)
        } catch (_: Exception) {
            raw.take(300)
        }
    }

    suspend fun get(
        path: String,
        params: Map<String, String?> = emptyMap(),
    ): String = execute(requestBuilder(url(path, params)).get().build())

    /** [get] for a reply that can be large, like a whole list. */
    suspend fun getLarge(
        path: String,
        params: Map<String, String?> = emptyMap(),
    ): String = execute(requestBuilder(url(path, params)).get().build(), transferClient)

    /** GET with an explicit Accept header, returning (content type, raw body). */
    suspend fun getRaw(
        path: String,
        accept: String,
        params: Map<String, String?> = emptyMap(),
    ): Pair<String, ByteArray> =
        withContext(Dispatchers.IO) {
            val request = requestBuilder(url(path, params)).get().header("Accept", accept).build()
            transferClient.newCall(request).execute().use { res ->
                val bytes = res.body?.bytes() ?: ByteArray(0)
                if (!res.isSuccessful) {
                    val raw = bytes.toString(Charsets.UTF_8)
                    throw ApiException(extractError(raw) ?: "Request failed with status ${res.code}", code = res.code.toString())
                }
                (res.header("Content-Type") ?: "") to bytes
            }
        }

    /** [post] for a body that can be large, like a prompt with inline images. */
    suspend fun postLarge(
        path: String,
        bodyJson: String,
    ): String = execute(requestBuilder(url(path)).post(bodyJson.toRequestBody(jsonMedia)).build(), transferClient)

    suspend fun post(
        path: String,
        bodyJson: String? = null,
        timeoutSeconds: Long? = null,
    ): String {
        val body = (bodyJson ?: "").toRequestBody(jsonMedia)
        val client =
            if (timeoutSeconds == null) {
                callClient
            } else {
                callClient
                    .newBuilder()
                    .readTimeout(timeoutSeconds, java.util.concurrent.TimeUnit.SECONDS)
                    .callTimeout(timeoutSeconds, java.util.concurrent.TimeUnit.SECONDS)
                    .build()
            }
        return execute(requestBuilder(url(path)).post(body).build(), client)
    }

    /**
     * POST work that can outlast a request. The server runs it as a job, so a
     * timeout or a lost connection here does not stop it; this waits for the
     * outcome and returns the reply the plain POST would have given.
     */
    suspend fun postJob(
        path: String,
        bodyJson: String? = null,
        timeoutSeconds: Long? = null,
        onProgress: (JobProgress) -> Unit = {},
    ): String = awaitJob(post("$path?async=1", bodyJson, timeoutSeconds), onProgress)

    /** Waits for the job a `?async=1` reply names. An older server answers directly; that reply passes through. */
    suspend fun awaitJob(
        reply: String,
        onProgress: (JobProgress) -> Unit = {},
    ): String {
        val id = ((json.parseToJsonElement(reply) as? JsonObject)?.get("job") as? JsonPrimitive)?.contentOrNull ?: return reply
        val key = ServerSignals.job(id)
        var recheckMs = JOB_RECHECK_MIN_MS
        var unreachableSince = 0L
        while (true) {
            val seen = ServerSignals.count(key)
            try {
                val data =
                    (json.parseToJsonElement(get("/api/jobs/$id")) as? JsonObject)?.get("data") as? JsonObject
                        ?: JsonObject(emptyMap())
                unreachableSince = 0L
                if ((data["state"] as? JsonPrimitive)?.contentOrNull == "done") {
                    val response = data["response"]?.toString().orEmpty()
                    val status = (data["status"] as? JsonPrimitive)?.intOrNull ?: 200
                    if (status >= 400) {
                        throw ApiException(extractError(response) ?: "Request failed with status $status", code = status.toString())
                    }
                    return response
                }
                onProgress(
                    JobProgress(
                        percent = (data["percent"] as? JsonPrimitive)?.intOrNull,
                        message = (data["message"] as? JsonPrimitive)?.contentOrNull.orEmpty(),
                    ),
                )
            } catch (e: IOException) {
                // The job keeps running while the phone is offline.
                val now = System.currentTimeMillis()
                if (unreachableSince == 0L) unreachableSince = now
                if (now - unreachableSince > JOB_UNREACHABLE_MS) throw e
            }
            ServerSignals.awaitChange(key, seen, recheckMs)
            recheckMs = (recheckMs * 2).coerceAtMost(JOB_RECHECK_MAX_MS)
        }
    }

    /**
     * POST to an absolute URL, ignoring the configured backend.
     *
     * Used by the test harness, which names the server to pair with.
     */
    suspend fun postAbsolute(
        absoluteUrl: String,
        path: String,
        bodyJson: String? = null,
    ): String {
        val base =
            "$absoluteUrl$path".toHttpUrlOrNull()
                ?: throw ApiException("Invalid backend URL: $absoluteUrl$path")
        val body = (bodyJson ?: "").toRequestBody(jsonMedia)
        return execute(requestBuilder(base.toString()).post(body).build())
    }

    suspend fun patch(
        path: String,
        bodyJson: String? = null,
    ): String {
        val body = (bodyJson ?: "").toRequestBody(jsonMedia)
        return execute(requestBuilder(url(path)).patch(body).build())
    }

    suspend fun put(
        path: String,
        bodyJson: String? = null,
    ): String {
        val body = (bodyJson ?: "").toRequestBody(jsonMedia)
        return execute(requestBuilder(url(path)).put(body).build())
    }

    suspend fun delete(
        path: String,
        params: Map<String, String?> = emptyMap(),
        bodyJson: String? = null,
    ): String {
        val b = requestBuilder(url(path, params))
        if (bodyJson != null) b.delete(bodyJson.toRequestBody(jsonMedia)) else b.delete()
        return execute(b.build())
    }

    /**
     * POST one file as a multipart field — the only call in the app that
     * sends binary (dictation audio). The file lives only for this request;
     * nothing here retains it.
     */
    suspend fun postMultipart(
        path: String,
        fieldName: String,
        fileName: String,
        bytes: ByteArray,
        contentType: String,
        onProgress: ((Int) -> Unit)? = null,
    ): String {
        val raw =
            if (onProgress != null) {
                okhttp3.MultipartBody.Part.createFormData(
                    fieldName,
                    fileName,
                    CountingRequestBody(bytes.toRequestBody(contentType.toMediaType()), bytes.size, onProgress),
                )
            } else {
                okhttp3.MultipartBody.Part.createFormData(
                    fieldName,
                    fileName,
                    bytes.toRequestBody(contentType.toMediaType()),
                )
            }
        val body =
            okhttp3.MultipartBody
                .Builder()
                .setType(okhttp3.MultipartBody.FORM)
                .addPart(raw)
                .build()
        return execute(requestBuilder(url(path)).post(body).build(), transferClient)
    }

    /**
     * Upload a file as 1 MiB raw chunks so one stalled or dropped request
     * cannot kill a large upload. The server returns the stored file's
     * envelope on the chunk that completes it.
     */
    suspend fun postChunked(
        path: String,
        fileName: String,
        bytes: ByteArray,
        onProgress: ((Int) -> Unit)? = null,
    ): String {
        val total = bytes.size
        val chunkSize = 1 shl 20
        var uploadId: String? = null
        var offset = 0
        var last = ""
        while (offset < total) {
            val end = minOf(offset + chunkSize, total)
            val builder =
                requestBuilder(url(path))
                    .header("X-Upload-Name", fileName.map { if (it.code in 0x20..0x7e) it else '_' }.joinToString(""))
                    .header("X-Upload-Total", total.toString())
                    .post(bytes.toRequestBody("application/octet-stream".toMediaType(), offset, end - offset))
            uploadId?.let { builder.header("X-Upload-Id", it) }
            last = execute(builder.build(), transferClient)
            offset = end
            onProgress?.invoke((offset.toLong() * 100 / total).toInt())
            if (offset < total) {
                uploadId =
                    ((json.parseToJsonElement(last) as? JsonObject)?.get("data") as? JsonObject)
                        ?.get("uploadId")
                        ?.let { (it as? JsonPrimitive)?.contentOrNull }
                        ?: throw ApiException("Upload failed")
            }
        }
        return last
    }

    /** Wraps a body to report how many bytes have hit the wire, for upload percent. */
    private class CountingRequestBody(
        private val delegate: okhttp3.RequestBody,
        private val total: Int,
        private val onProgress: (Int) -> Unit,
    ) : okhttp3.RequestBody() {
        override fun contentType() = delegate.contentType()

        override fun contentLength() = delegate.contentLength()

        override fun writeTo(sink: okio.BufferedSink) {
            val counting =
                object : okio.ForwardingSink(sink) {
                    var written = 0

                    override fun write(
                        source: okio.Buffer,
                        byteCount: Long,
                    ) {
                        super.write(source, byteCount)
                        written += byteCount.toInt()
                        onProgress((written.toLong() * 100 / total.coerceAtLeast(1)).toInt())
                    }
                }
            counting.buffer().use { buffered -> delegate.writeTo(buffered) }
        }
    }

    /** Decode `{ success, data }` — throws ApiException on failure envelope. */
    fun <T> unwrap(
        raw: String,
        dataSerializer: KSerializer<T>,
        action: String,
    ): T {
        val root =
            try {
                json.parseToJsonElement(raw) as? JsonObject
            } catch (_: Exception) {
                null
            } ?: throw ApiException("Failed to $action")
        val success = (root["success"] as? JsonPrimitive)?.booleanOrNull ?: true
        if (!success) {
            throw ApiException((root["error"] as? JsonPrimitive)?.contentOrNull ?: "Failed to $action")
        }
        val data = root["data"] ?: throw ApiException("Failed to $action")
        if (data is JsonPrimitive && data.contentOrNull == null) {
            @Suppress("UNCHECKED_CAST")
            return null as T
        }
        return json.decodeFromJsonElement(dataSerializer, data)
    }

    /** Like [unwrapOrRaw], but decodes `data` with a Wire JsonAdapter — for
     *  shared-protobuf payloads that kotlinx cannot serialize. */
    fun <T> unwrapOrRawAdapter(
        raw: String,
        adapter: JsonAdapter<T>,
        action: String,
    ): T {
        val root =
            try {
                json.parseToJsonElement(raw)
            } catch (_: Exception) {
                throw ApiException("Failed to $action")
            }
        val data =
            if (root is JsonObject && root.containsKey("success") && root.containsKey("data")) {
                val success = (root["success"] as? JsonPrimitive)?.booleanOrNull ?: true
                if (!success) {
                    throw ApiException((root["error"] as? JsonPrimitive)?.contentOrNull ?: "Failed to $action")
                }
                root["data"]!!
            } else {
                root
            }
        if (data is JsonPrimitive && data.contentOrNull == null) {
            @Suppress("UNCHECKED_CAST")
            return null as T
        }
        return adapter.fromJson(data.toString())
            ?: throw ApiException("Failed to $action")
    }

    /** Decode envelope-or-raw payloads (fs/assist return `data ?? body`). */
    fun <T> unwrapOrRaw(
        raw: String,
        dataSerializer: KSerializer<T>,
        action: String,
    ): T {
        val root =
            try {
                json.parseToJsonElement(raw)
            } catch (_: Exception) {
                throw ApiException("Failed to $action")
            }
        if (root is JsonObject && root.containsKey("success") && root.containsKey("data")) {
            val success = (root["success"] as? JsonPrimitive)?.booleanOrNull ?: true
            if (!success) {
                throw ApiException((root["error"] as? JsonPrimitive)?.contentOrNull ?: "Failed to $action")
            }
            val data = root["data"]!!
            if (data is JsonPrimitive && data.contentOrNull == null) {
                @Suppress("UNCHECKED_CAST")
                return null as T
            }
            return json.decodeFromJsonElement(dataSerializer, data)
        }
        return json.decodeFromJsonElement(dataSerializer, root)
    }
}

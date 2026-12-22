package com.console.mobile.core.update

import android.content.Intent
import android.net.Uri
import android.provider.Settings
import androidx.core.content.FileProvider
import com.console.mobile.AppContainer
import com.console.mobile.BuildConfig
import com.console.mobile.SharedNative
import com.console.mobile.core.net.NetworkMonitor
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import okhttp3.OkHttpClient
import okhttp3.Request
import java.io.File
import java.io.FileOutputStream
import java.io.IOException

private const val RELEASE_BASE = "https://github.com/Adelodunpeter25/console/releases/download/console-android"

/** `latest.json` published next to the APK by the console-android workflow. */
@Serializable
data class UpdateManifest(
    val versionCode: Int,
    val versionName: String,
    /** Size of the download; asked of the file itself when the manifest does not say. */
    val sizeBytes: Long? = null,
)

/** Tries in a row without a single new byte before a download gives up. */
private const val MAX_STALLED_TRIES = 6

private val json = Json { ignoreUnknownKeys = true }

fun parseUpdateManifest(text: String): UpdateManifest = json.decodeFromString(text)

fun UpdateManifest.isNewerThan(installedVersionCode: Int): Boolean = SharedNative.updateIsNewer(versionCode.toLong(), installedVersionCode.toLong())

object AppUpdater {
    private val installedVersionCode get() = BuildConfig.VERSION_CODE

    /** The published manifest when it is newer than this install, else null. */
    fun checkForUpdate(): UpdateManifest? {
        val request = Request.Builder().url("$RELEASE_BASE/latest.json").build()
        AppContainer.httpCallClient.newCall(request).execute().use { response ->
            if (!response.isSuccessful) throw IOException("Update check failed (HTTP ${response.code})")
            val manifest = parseUpdateManifest(response.body!!.string())
            if (!manifest.isNewerThan(installedVersionCode)) return null
            return manifest.copy(sizeBytes = manifest.sizeBytes ?: downloadSize())
        }
    }

    private fun downloadSize(): Long? =
        runCatching {
            val request =
                Request
                    .Builder()
                    .url("$RELEASE_BASE/app-release.apk")
                    .method("HEAD", null)
                    .build()
            AppContainer.httpCallClient.newCall(request).execute().use { response ->
                response.header("Content-Length")?.toLongOrNull()?.takeIf { response.isSuccessful && it > 0 }
            }
        }.getOrNull()

    private fun updatesDir() = File(AppContainer.appContext.cacheDir, "updates")

    /** Blocking; call off the main thread. */
    fun deleteDownloads() {
        updatesDir().deleteRecursively()
    }

    /**
     * Downloads the APK, reporting 0..1 progress when the size is known. A
     * connection that drops costs nothing already fetched: the rest is asked for
     * again, also by a later call.
     */
    suspend fun download(onProgress: (Float) -> Unit): File {
        val dir = updatesDir().apply { mkdirs() }
        val target = File(dir, "app-release.apk")
        val part = File(dir, "app-release.apk.part")
        val tag = File(dir, "app-release.apk.etag")
        val client =
            AppContainer.httpCallClient
                .newBuilder()
                .callTimeout(0, java.util.concurrent.TimeUnit.SECONDS)
                .build()
        var stalled = 0
        while (true) {
            val before = part.length()
            try {
                fetchRest(client, part, tag, onProgress)
                break
            } catch (e: IOException) {
                stalled = if (part.length() > before) 0 else stalled + 1
                if (stalled >= MAX_STALLED_TRIES) throw e
                NetworkMonitor.waitForRetry((1_000L shl stalled).coerceAtMost(30_000L))
            }
        }
        target.delete()
        if (!part.renameTo(target)) throw IOException("Unable to save the update.")
        tag.delete()
        return target
    }

    /**
     * Append what [part] still lacks. The release is replaced in place, so the
     * rest only counts if the file is still the one [part] came from: If-Range
     * makes the server send the whole new file otherwise.
     */
    private fun fetchRest(
        client: OkHttpClient,
        part: File,
        tag: File,
        onProgress: (Float) -> Unit,
    ) {
        val etag = runCatching { tag.readText() }.getOrNull().orEmpty()
        if (etag.isEmpty()) part.delete()
        val have = part.length()
        val request = Request.Builder().url("$RELEASE_BASE/app-release.apk").header("Accept-Encoding", "identity")
        if (have > 0) request.header("Range", "bytes=$have-").header("If-Range", etag)
        client.newCall(request.build()).execute().use { response ->
            if (response.code == 416) {
                part.delete()
                tag.delete()
                throw IOException("The update changed while downloading.")
            }
            // Asking again will not change a refusal.
            if (response.code in 400..499) throw IllegalStateException("Download failed (HTTP ${response.code})")
            if (!response.isSuccessful) throw IOException("Download failed (HTTP ${response.code})")
            val resumed = response.code == 206 && response.header("Content-Range")?.startsWith("bytes $have-") == true
            if (response.code == 206 && !resumed) throw IOException("Download could not be resumed.")
            if (!resumed) {
                // A weak tag does not promise the same bytes, so it cannot be resumed from.
                val fresh = response.header("ETag")?.takeIf { it.isNotEmpty() && !it.startsWith("W/") }
                part.delete()
                if (fresh != null) tag.writeText(fresh) else tag.delete()
            }
            val body = response.body ?: throw IOException("Download failed (empty reply)")
            var read = if (resumed) have else 0L
            val total = body.contentLength().let { if (it > 0) it + read else 0L }
            body.byteStream().use { input ->
                FileOutputStream(part, resumed).use { output ->
                    val buffer = ByteArray(64 * 1024)
                    while (true) {
                        val n = input.read(buffer)
                        if (n < 0) break
                        output.write(buffer, 0, n)
                        read += n
                        if (total > 0) onProgress(read.toFloat() / total)
                    }
                }
            }
            if (total > 0 && part.length() != total) throw IOException("The download was cut off.")
        }
    }

    /**
     * Hands the APK to the system installer. Returns false when the user has
     * not yet allowed installs from this app; the settings page for that is
     * opened instead and they tap Install again afterwards.
     */
    fun install(apk: File): Boolean {
        val context = AppContainer.appContext
        if (!context.packageManager.canRequestPackageInstalls()) {
            context.startActivity(
                Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.parse("package:${context.packageName}"))
                    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
            )
            return false
        }
        val uri = FileProvider.getUriForFile(context, "${context.packageName}.updates", apk)
        // The installer takes the foreground and Android may kill this process
        // while it runs, so give queued draft pushes their head start now
        // rather than relying on the background flush that follows.
        AppContainer.chatRepository.flushPendingDrafts()
        context.startActivity(
            Intent(Intent.ACTION_VIEW)
                .setDataAndType(uri, "application/vnd.android.package-archive")
                .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK),
        )
        return true
    }
}

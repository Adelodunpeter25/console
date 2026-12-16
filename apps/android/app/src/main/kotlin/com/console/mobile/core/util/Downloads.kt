package com.console.mobile.core.util

import android.content.ContentValues
import android.content.Context
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.provider.MediaStore
import java.io.File
import java.io.FileOutputStream

/**
 * Result of saving a file into the device's shared Downloads folder.
 * [displayName] is the name actually used (a collision gets a numeric suffix).
 */
data class SavedDownload(val uri: Uri?, val displayName: String)

/**
 * Write [bytes] into the public Downloads folder. On Android 10+ this goes
 * through MediaStore so the file is visible in the Downloads app and owned by
 * the user, not the app sandbox. Older versions use the shared Downloads dir.
 */
fun saveToDownloads(context: Context, fileName: String, bytes: ByteArray): SavedDownload {
    val safe = fileName.replace(Regex("[^A-Za-z0-9._-]"), "_").ifBlank { "download" }
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
        val resolver = context.contentResolver
        var name = safe
        var n = 2
        while (resolver.query(
            MediaStore.Downloads.EXTERNAL_CONTENT_URI,
            arrayOf(MediaStore.Downloads._ID),
            "${MediaStore.Downloads.DISPLAY_NAME}=?",
            arrayOf(name),
            null,
        )?.use { it.count > 0 } == true) {
            name = uniqueName(safe, n++)
        }
        val values = ContentValues().apply {
            put(MediaStore.Downloads.DISPLAY_NAME, name)
            put(MediaStore.Downloads.MIME_TYPE, "application/octet-stream")
            put(MediaStore.Downloads.IS_PENDING, 1)
        }
        val uri = resolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values)
            ?: throw IllegalStateException("Could not create a Downloads entry")
        try {
            resolver.openOutputStream(uri)?.use { it.write(bytes) }
                ?: throw IllegalStateException("Could not open Downloads entry")
            values.clear()
            values.put(MediaStore.Downloads.IS_PENDING, 0)
            resolver.update(uri, values, null, null)
        } catch (e: Exception) {
            resolver.delete(uri, null, null)
            throw e
        }
        return SavedDownload(uri, name)
    }
    val dir = Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOWNLOADS)
    dir.mkdirs()
    var name = safe
    var file = File(dir, name)
    var n = 2
    while (file.exists()) {
        name = uniqueName(safe, n++)
        file = File(dir, name)
    }
    FileOutputStream(file).use { it.write(bytes) }
    return SavedDownload(Uri.fromFile(file), name)
}

private fun uniqueName(name: String, n: Int): String {
    val dot = name.lastIndexOf('.')
    return if (dot > 0) "${name.substring(0, dot)} ($n)${name.substring(dot)}" else "$name ($n)"
}

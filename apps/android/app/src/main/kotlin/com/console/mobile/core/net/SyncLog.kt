package com.console.mobile.core.net

import android.content.Context
import java.io.File
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import java.util.concurrent.Executors

/**
 * A plain record of how the live connections behaved: each drop, reconnect,
 * reload and wake, one line apiece, so a stale screen can be explained after
 * the fact. Kept as files/logs/sync.log, rolled over at 2 MB.
 */
object SyncLog {
    private const val MAX_BYTES = 2L * 1024 * 1024
    private val writer = Executors.newSingleThreadExecutor()
    private val time = SimpleDateFormat("yyyy-MM-dd HH:mm:ss.SSS", Locale.US)

    @Volatile private var file: File? = null

    fun start(context: Context) {
        file = File(context.filesDir, "logs/sync.log")
    }

    fun note(line: String) {
        val target = file ?: return
        val stamped = time.format(Date()) + " " + line + "\n"
        writer.execute {
            runCatching {
                target.parentFile?.mkdirs()
                if (target.length() > MAX_BYTES) target.renameTo(File(target.path + ".1"))
                target.appendText(stamped)
            }
        }
    }
}

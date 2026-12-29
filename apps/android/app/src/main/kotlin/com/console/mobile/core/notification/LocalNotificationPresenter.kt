package com.console.mobile.core.notification

import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.graphics.BitmapFactory
import android.os.Build
import androidx.core.app.NotificationCompat
import com.console.mobile.MainActivity
import com.console.mobile.R

object LocalNotificationPresenter {
    const val CHANNEL_ID = "console_general"
    const val UPDATE_CHANNEL_ID = "console_updates"
    const val EXTRA_THREAD_ID = "extra_thread_id"
    const val EXTRA_SERVER_ID = "extra_server_id"

    fun ensureChannelCreated(context: Context) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return
        val nm = context.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
        if (nm.getNotificationChannel(CHANNEL_ID) == null) {
            val channel =
                NotificationChannel(
                    CHANNEL_ID,
                    "Console",
                    NotificationManager.IMPORTANCE_HIGH,
                )
            nm.createNotificationChannel(channel)
        }
        if (nm.getNotificationChannel(UPDATE_CHANNEL_ID) == null) {
            val channel =
                NotificationChannel(
                    UPDATE_CHANNEL_ID,
                    "App Updates",
                    NotificationManager.IMPORTANCE_DEFAULT,
                )
            nm.createNotificationChannel(channel)
        }
    }

    private fun notificationId(sessionId: String): Int = sessionId.hashCode()

    /**
     * Drop a chat's notification, if one is showing. The chat was read — here
     * or on another device — so its banner must not outlive the unread dot.
     */
    fun clear(
        context: Context,
        sessionId: String,
    ) {
        if (sessionId.isEmpty()) return
        val nm = context.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
        nm.cancel(notificationId(sessionId))
    }

    fun showNotification(
        context: Context,
        title: String,
        body: String,
        sessionId: String,
        subtitle: String = "",
        serverId: String? = null,
    ) {
        ensureChannelCreated(context)
        val nm = context.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
        val intent =
            Intent(context, MainActivity::class.java).apply {
                flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
                putExtra(EXTRA_THREAD_ID, sessionId)
                serverId?.let { putExtra(EXTRA_SERVER_ID, it) }
            }
        val pendingIntent =
            PendingIntent.getActivity(
                context,
                sessionId.hashCode(),
                intent,
                PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
            )
        val appIconBitmap =
            runCatching {
                BitmapFactory.decodeResource(context.resources, R.mipmap.ic_launcher)
            }.getOrNull()

        val builder =
            NotificationCompat
                .Builder(context, CHANNEL_ID)
                .setSmallIcon(R.mipmap.ic_launcher)
                .apply {
                    if (appIconBitmap != null) {
                        setLargeIcon(appIconBitmap)
                    }
                }.setContentTitle(title)
                .setContentText(body)
                .setStyle(NotificationCompat.BigTextStyle().bigText(body))
                .setAutoCancel(true)
                .setContentIntent(pendingIntent)
                .setPriority(NotificationCompat.PRIORITY_HIGH)
        if (subtitle.isNotEmpty()) {
            builder.setSubText(subtitle)
        }
        val notif = builder.build()
        // The event stream and a push can both report one event; alert once.
        val showing =
            nm.activeNotifications
                .firstOrNull { it.id == notificationId(sessionId) }
                ?.notification
                ?.extras
        if (showing?.getCharSequence(NotificationCompat.EXTRA_TITLE)?.toString() == title &&
            showing.getCharSequence(NotificationCompat.EXTRA_TEXT)?.toString() == body
        ) {
            return
        }
        nm.notify(notificationId(sessionId), notif)
    }

    fun consumeLaunchToken(
        context: Context,
        intent: Intent?,
        threadId: String,
    ): Boolean {
        if (threadId.isEmpty()) return false
        intent?.removeExtra(EXTRA_THREAD_ID)
        intent?.removeExtra(EXTRA_SERVER_ID)
        return true
    }
}

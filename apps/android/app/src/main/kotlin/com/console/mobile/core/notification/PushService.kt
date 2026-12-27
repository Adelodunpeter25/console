package com.console.mobile.core.notification

import android.util.Log
import com.console.mobile.AppContainer
import com.google.firebase.messaging.FirebaseMessagingService
import com.google.firebase.messaging.RemoteMessage
import org.json.JSONObject

/** Notifications for when the app is closed or asleep, delivered by FCM. */
class PushService : FirebaseMessagingService() {
    override fun onNewToken(token: String) {
        AppContainer.pushRegistration.register()
    }

    override fun onMessageReceived(message: RemoteMessage) {
        val box = message.data["box"] ?: return
        val key = AppContainer.pushRegistration.privateKey() ?: return
        val event =
            runCatching { JSONObject(PushCrypto.open(key, box)) }
                .onFailure { Log.w("Push", "Could not open a notification", it) }
                .getOrNull() ?: return
        val sessionId = event.optString("session_id")
        if (event.optString("kind") == "clear") {
            LocalNotificationPresenter.clear(this, sessionId)
            return
        }
        // On screen, the live event stream already decides what to show.
        if (AppForegroundTracker.isForeground.value) return
        LocalNotificationPresenter.showNotification(
            this,
            event.optString("title"),
            event.optString("body"),
            sessionId,
            event.optString("subtitle"),
            AppContainer.pushRegistration.connectionFor(event.optString("server_id")),
        )
    }
}

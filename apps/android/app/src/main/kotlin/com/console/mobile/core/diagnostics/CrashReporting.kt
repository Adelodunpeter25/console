package com.console.mobile.core.diagnostics

import android.content.Context
import com.console.mobile.BuildConfig
import io.sentry.SentryEvent
import io.sentry.SentryOptions
import io.sentry.android.core.SentryAndroid

/**
 * Sentry crash reporting for the Android app, started from
 * [com.console.mobile.ConsoleApplication]. A build without a DSN never starts
 * the SDK.
 */
object CrashReporting {
    fun start(context: Context) {
        if (BuildConfig.SENTRY_DSN.isBlank()) return
        SentryAndroid.init(context) { options ->
            options.dsn = BuildConfig.SENTRY_DSN
            options.environment = if (BuildConfig.DEBUG) "dev" else "production"
            options.release = "com.console.mobile@${BuildConfig.VERSION_NAME}+${BuildConfig.VERSION_CODE}"
            options.isEnableAutoSessionTracking = false
            options.tracesSampleRate = 0.0
            options.isSendDefaultPii = false
            options.beforeSend = SentryOptions.BeforeSendCallback { event, _ -> scrubbed(event) }
        }
    }

    private fun scrubbed(event: SentryEvent): SentryEvent {
        event.exceptions?.forEach { exception ->
            exception.value = exception.value?.let(::scrub)
        }
        event.message?.message = event.message?.message?.let(::scrub)
        return event
    }

    // Server URLs and iroh node ids are user-specific; keep the crash, drop the address.
    private fun scrub(text: String): String =
        text
            .replace(Regex("console-iroh://\\S+"), "[node]")
            .replace(Regex("https?://\\S+"), "[url]")
}

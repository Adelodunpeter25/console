package com.console.mobile.core.diagnostics

import android.content.Context
import com.console.mobile.BuildConfig
import io.sentry.android.core.SentryAndroid
import io.sentry.SentryLevel

/**
 * Sentry crash reporting for the Android app. Initialised once from
 * [com.console.mobile.ConsoleApplication]. A build without a DSN (forks,
 * builds without the local config) never initialises the SDK at all.
 */
object CrashReporting {
    @Volatile
    private var started = false

    fun start(context: Context, isEnabled: () -> Boolean) {
        if (started || BuildConfig.SENTRY_DSN.isBlank()) return
        started = true
        SentryAndroid.init(context) { options ->
            options.dsn = BuildConfig.SENTRY_DSN
            options.environment = if (BuildConfig.DEBUG) "dev" else "production"
            options.release = "com.console.mobile@${BuildConfig.VERSION_NAME}+${BuildConfig.VERSION_CODE}"
            options.isEnableAutoSessionTracking = false
            options.tracesSampleRate = 0.0
            options.isSendDefaultPii = false
            options.dataCollection.userInfo = false
            options.beforeSend = io.sentry.SentryOptions.BeforeSendCallback { event, _ ->
                if (isEnabled()) scrubbed(event) else null
            }
            options.setDiagnosticLevel(SentryLevel.WARNING)
        }
    }

    private fun scrubbed(event: io.sentry.SentryEvent): io.sentry.SentryEvent {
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

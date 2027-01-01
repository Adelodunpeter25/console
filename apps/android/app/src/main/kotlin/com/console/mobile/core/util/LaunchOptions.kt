package com.console.mobile.core.util

import android.content.Intent

/**
 * Adb extras that jump the app straight to a screen for QA/screenshots, in the
 * spirit of the reference client's demo harness. All are optional; with none
 * set the app opens normally.
 *
 *   --es route <home|chat[:<id>]|pilot|pullrequests|usage|settings[:<section>]|files|terminal|changes>
 *   --ez demo true          show seeded demo content instead of the live list
 *   --ez big true           use a wide window size on tablets (visual check)
 *   --es wallpaper <path>   not used yet; accepted for parity with the harness
 *
 * Because the harness clears app data before each launch, these are safe to
 * read on every cold start: they describe one reproducible run.
 */
data class LaunchOptions(
    val route: LaunchRoute? = null,
    val demo: Boolean = false,
    val big: Boolean = false,
    val wallpaper: String? = null,
) {
    companion object {
        const val EXTRA_ROUTE = "com.console.mobile.ROUTE"
        const val EXTRA_DEMO = "com.console.mobile.DEMO"
        const val EXTRA_BIG = "com.console.mobile.BIG"
        const val EXTRA_WALLPAPER = "com.console.mobile.WALLPAPER"

        fun from(intent: Intent?): LaunchOptions {
            if (intent == null) return LaunchOptions()
            val raw = intent.getStringExtra(EXTRA_ROUTE)?.trim().orEmpty()
            return LaunchOptions(
                route = if (raw.isEmpty()) null else LaunchRoute.parse(raw),
                demo = intent.getBooleanExtra(EXTRA_DEMO, false),
                big = intent.getBooleanExtra(EXTRA_BIG, false),
                wallpaper = intent.getStringExtra(EXTRA_WALLPAPER)?.trim()?.takeIf { it.isNotEmpty() },
            ).also {
                // Consume so a recreated Activity (rotation) cannot replay the launch.
                intent.removeExtra(EXTRA_ROUTE)
                intent.removeExtra(EXTRA_DEMO)
                intent.removeExtra(EXTRA_BIG)
                intent.removeExtra(EXTRA_WALLPAPER)
            }
        }
    }
}

/** A destination requested at launch. [argument] is the session id or settings section when present. */
sealed class LaunchRoute {
    data object Home : LaunchRoute()

    data object Pilot : LaunchRoute()

    data object PullRequests : LaunchRoute()

    data object Usage : LaunchRoute()

    data object Settings : LaunchRoute()

    data object Files : LaunchRoute()

    data object Terminal : LaunchRoute()

    data object Changes : LaunchRoute()

    data class Chat(
        val sessionId: String? = null,
    ) : LaunchRoute()

    companion object {
        fun parse(raw: String): LaunchRoute? {
            val parts = raw.split(":", limit = 2)
            val name = parts[0].lowercase()
            val arg = parts.getOrNull(1)?.trim()?.takeIf { it.isNotEmpty() }
            return when (name) {
                "home" -> Home
                "chat" -> Chat(arg)
                "pilot" -> Pilot
                "pullrequests", "prs" -> PullRequests
                "usage" -> Usage
                "settings" -> Settings
                "files" -> Files
                "terminal" -> Terminal
                "changes" -> Changes
                else -> null
            }
        }
    }
}

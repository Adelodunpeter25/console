package com.console.mobile.feature.pilot

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import com.console.mobile.AppContainer
import com.console.mobile.data.api.SessionChild
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext

/** The sessions below a pilot, read from its server and kept fresh while the chat is open. */
@Composable
internal fun rememberPilotChildren(
    sessionId: String,
    isPilot: Boolean,
    /** Changes when something below the pilot may have changed, so the list is read again. */
    refreshKey: Any?,
): List<SessionChild> {
    var children by remember(sessionId) { mutableStateOf<List<SessionChild>>(emptyList()) }
    LaunchedEffect(sessionId, isPilot, refreshKey) {
        if (!isPilot) return@LaunchedEffect
        val serverId = AppContainer.chatServerRouter.serverOrDefault(sessionId) ?: return@LaunchedEffect
        while (true) {
            val api = AppContainer.settingsServers.api(serverId)
            val fresh = runCatching { withContext(Dispatchers.IO) { api?.getSessionChildren(sessionId) } }.getOrNull()
            if (fresh != null) children = fresh
            // Working sessions end without telling this chat, so it asks again while it is open.
            delay(8_000)
        }
    }
    return children
}

/** The composer pill: a count, and what needs a look when something does. */
internal fun pilotPillLabel(children: List<SessionChild>): String {
    val needs = children.count { it.state == "waiting" }
    val working = children.count { it.state == "running" }
    val n = children.size
    val head = if (n == 1) "1 session" else "$n sessions"
    return when {
        needs > 0 -> "$head · $needs needs you"
        working > 0 -> "$head · $working working"
        else -> head
    }
}

internal fun childSummary(children: List<SessionChild>): String {
    if (children.isEmpty()) return "No sessions yet"
    val working = children.count { it.state == "running" }
    val needs = children.count { it.state == "waiting" }
    val n = children.size
    val head = if (n == 1) "1 session" else "$n sessions"
    val parts = mutableListOf<String>()
    if (working > 0) parts += "$working working"
    if (needs > 0) parts += "$needs needs you"
    return if (parts.isEmpty()) "$head · all done" else head + " · " + parts.joinToString(" · ")
}

package com.console.mobile.feature.pullrequests

import androidx.compose.ui.graphics.Color
import com.console.mobile.ui.theme.NewTheme
import console.v1.PullRequestSummary
import java.time.Duration
import java.time.Instant

/** Wire state to colour. The server decides every label; the client only picks a tint. */
fun prStateTint(pr: PullRequestSummary): Color =
    when {
        pr.state == "merged" -> NewTheme.VisualSeries[4]
        pr.state == "closed" -> NewTheme.Danger
        pr.is_draft -> NewTheme.TextMuted
        else -> NewTheme.Success
    }

fun checksTint(state: String): Color =
    when (state) {
        "passing" -> NewTheme.Success
        "failing" -> NewTheme.Danger
        "pending" -> NewTheme.Warning
        else -> NewTheme.TextMuted
    }

fun checksLabel(state: String): String? =
    when (state) {
        "passing" -> "Checks passing"
        "failing" -> "Checks failing"
        "pending" -> "Checks running"
        else -> null
    }

fun prTimeAgo(iso: String): String {
    val then = runCatching { Instant.parse(iso) }.getOrNull() ?: return ""
    val minutes = Duration.between(then, Instant.now()).toMinutes().coerceAtLeast(0)
    return when {
        minutes < 1 -> "just now"
        minutes < 60 -> "${minutes}m ago"
        minutes < 60 * 24 -> "${minutes / 60}h ago"
        else -> "${minutes / (60 * 24)}d ago"
    }
}

fun prRepoName(pr: PullRequestSummary): String = "${pr.repo_owner}/${pr.repo_name}"

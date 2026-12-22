package com.console.mobile.feature.home

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.SwipeToDismissBox
import androidx.compose.material3.SwipeToDismissBoxValue
import androidx.compose.material3.Text
import androidx.compose.material3.rememberSwipeToDismissBoxState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.console.mobile.AppContainer
import com.console.mobile.core.chat.isSessionTitlePending
import com.console.mobile.core.util.formatRelativeTime
import com.console.mobile.data.model.SessionRowStatus
import com.console.mobile.ui.components.common.new.BoxIconVector
import com.console.mobile.ui.components.common.new.RollingDotSpinner
import com.console.mobile.ui.components.common.new.ServerIconVector
import com.console.mobile.ui.components.confirmAlert
import com.console.mobile.ui.theme.ConsoleMonoFamily
import com.console.mobile.ui.theme.NewTheme
import console.v1.SessionListItem
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.AlertTriangle
import io.github.lyxnx.compose.ui.tablericons.outline.Bolt
import io.github.lyxnx.compose.ui.tablericons.outline.Calendar
import io.github.lyxnx.compose.ui.tablericons.outline.Check
import io.github.lyxnx.compose.ui.tablericons.outline.Clock
import io.github.lyxnx.compose.ui.tablericons.outline.Mail
import io.github.lyxnx.compose.ui.tablericons.outline.MailOpened
import io.github.lyxnx.compose.ui.tablericons.outline.Pencil
import io.github.lyxnx.compose.ui.tablericons.outline.Refresh
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

private const val SWIPE_COMMIT_FRACTION = 0.7f

/** Matches the desktop sidebar's dimming of settled chats. */
private const val SETTLED_ROW_ALPHA = 0.7f

@OptIn(ExperimentalFoundationApi::class)
@Composable
internal fun SessionRow(
    session: SessionListItem,
    projectName: String,
    branch: String?,
    rowStatus: SessionRowStatus,
    isDraft: Boolean,
    hasAutomation: Boolean = false,
    hasWebhook: Boolean = false,
    hostLabel: String? = null,
    onClick: () -> Unit,
    onLongPress: () -> Unit,
    /** Called after a swipe settles or reactivates the chat, so the screen can offer Undo. */
    onSettled: (session: SessionListItem, nowSettled: Boolean) -> Unit = { _, _ -> },
) {
    val titlePending = isSessionTitlePending(session)
    val currentSession by rememberUpdatedState(session)
    val boxName = session.box?.name?.takeIf { it.isNotBlank() }
    val swipeState =
        rememberSwipeToDismissBoxState(
            // A slow vertical scroll with a slightly diagonal thumb easily passes the
            // default half-width threshold, so a deliberate, long swipe is required.
            positionalThreshold = { totalDistance -> totalDistance * SWIPE_COMMIT_FRACTION },
            confirmValueChange = { value ->
                val target = currentSession
                when (value) {
                    SwipeToDismissBoxValue.StartToEnd -> {
                        if (readAction(target) != null) toggleRead(target)
                    }

                    SwipeToDismissBoxValue.EndToStart -> {
                        val nowSettled = (target.settled_at ?: 0L) <= 0
                        settle(target)
                        onSettled(target, nowSettled)
                    }

                    SwipeToDismissBoxValue.Settled -> {
                        Unit
                    }
                }
                false
            },
        )
    SwipeToDismissBox(
        state = swipeState,
        enableDismissFromStartToEnd = readAction(session) != null,
        enableDismissFromEndToStart = true,
        backgroundContent = {
            // Drawn only mid-swipe: at rest it sat behind the rounded row and
            // showed through the corners as dark arcs.
            if (swipeState.dismissDirection != SwipeToDismissBoxValue.Settled) {
                SwipeBackground(
                    direction = swipeState.dismissDirection,
                    readAction = readAction(session),
                    isSettled = (session.settled_at ?: 0L) > 0,
                )
            }
        },
    ) {
        Row(
            modifier =
                Modifier
                    .fillMaxWidth()
                    .clip(RoundedCornerShape(16.dp))
                    .background(NewTheme.Background)
                    // Settled chats read as archived, like the desktop sidebar.
                    .alpha(if ((session.settled_at ?: 0L) > 0 || (session.snoozed_until ?: 0L) > System.currentTimeMillis()) SETTLED_ROW_ALPHA else 1f)
                    .combinedClickable(onClick = onClick, onLongClick = onLongPress)
                    .padding(horizontal = 12.dp, vertical = 10.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Box(
                modifier = Modifier.padding(end = 14.dp).size(20.dp),
                contentAlignment = Alignment.Center,
            ) {
                when (rowStatus) {
                    SessionRowStatus.Running -> {
                        RollingDotSpinner(
                            color = NewTheme.Accent,
                            modifier = Modifier.size(19.dp),
                        )
                    }

                    SessionRowStatus.NeedsAttention -> {
                        Icon(
                            TablerIcons.Outline.AlertTriangle,
                            contentDescription = "Needs attention",
                            tint = NewTheme.Warning,
                            modifier = Modifier.size(20.dp),
                        )
                    }

                    SessionRowStatus.Unread -> {
                        Box(
                            modifier = Modifier.size(14.dp).clip(CircleShape).background(NewTheme.Accent),
                        )
                    }

                    SessionRowStatus.Done -> {
                        Icon(
                            TablerIcons.Outline.Check,
                            contentDescription = "Ready",
                            tint = NewTheme.TextMuted,
                            modifier = Modifier.size(20.dp),
                        )
                    }

                    SessionRowStatus.Snoozed -> {
                        Icon(TablerIcons.Outline.Clock, contentDescription = "Snoozed", tint = NewTheme.TextMuted, modifier = Modifier.size(19.dp))
                    }

                    SessionRowStatus.Quiet -> {
                        Box(
                            modifier = Modifier.size(11.dp).clip(CircleShape).background(NewTheme.TextGhost),
                        )
                    }
                }
            }

            Column(modifier = Modifier.weight(1f).padding(end = 10.dp), verticalArrangement = Arrangement.spacedBy(3.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    if (titlePending) {
                        var dots by remember(session.id) { mutableStateOf(0) }
                        LaunchedEffect(session.id) {
                            while (true) {
                                delay(400)
                                dots = (dots + 1) % 4
                            }
                        }
                        Text(
                            "Generating title" + ".".repeat(dots),
                            color = NewTheme.TextMuted,
                            fontSize = 16.sp,
                            fontStyle = FontStyle.Italic,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                            modifier = Modifier.weight(1f, fill = false),
                        )
                    } else {
                        Text(
                            session.title,
                            color = NewTheme.TextPrimary,
                            fontSize = 16.sp,
                            fontWeight = if (showsUnreadDot(session)) FontWeight.Bold else FontWeight.SemiBold,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                            modifier = Modifier.weight(1f, fill = false),
                        )
                    }
                    if (hasAutomation) {
                        Icon(
                            TablerIcons.Outline.Calendar,
                            contentDescription = "Scheduled automation",
                            tint = NewTheme.Accent,
                            modifier = Modifier.padding(start = 6.dp).size(13.dp),
                        )
                    }
                    if (hasWebhook) {
                        Icon(
                            TablerIcons.Outline.Bolt,
                            contentDescription = "Active webhook",
                            tint = NewTheme.Accent,
                            modifier = Modifier.padding(start = 5.dp).size(13.dp),
                        )
                    }
                    if (isDraft) {
                        Icon(
                            TablerIcons.Outline.Pencil,
                            contentDescription = "Unsent draft",
                            tint = NewTheme.TextMuted,
                            modifier = Modifier.padding(start = 6.dp).size(13.dp),
                        )
                    }
                }
                when (session.launch_state) {
                    "provisioning" -> {
                        SubLine(if (session.launch_kind == "box") "Creating box…" else "Creating worktree…", NewTheme.Accent)
                    }

                    "failed" -> {
                        SubLine(if (session.launch_kind == "box") "Box failed" else "Worktree failed", NewTheme.Danger)
                    }

                    else -> {
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                        ) {
                            if (!hostLabel.isNullOrBlank()) {
                                Row(
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.spacedBy(3.dp),
                                ) {
                                    Icon(
                                        ServerIconVector,
                                        contentDescription = hostLabel,
                                        tint = NewTheme.TextSecondary,
                                        modifier = Modifier.size(12.dp),
                                    )
                                    Text(
                                        hostLabel,
                                        color = NewTheme.TextSecondary,
                                        fontSize = 12.sp,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis,
                                    )
                                }
                            }
                            if (boxName != null) {
                                if (projectName.isNotBlank()) {
                                    SubLine(projectName, NewTheme.TextMuted)
                                }
                                Row(
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.spacedBy(4.dp),
                                ) {
                                    Icon(
                                        BoxIconVector,
                                        contentDescription = "Box",
                                        tint = NewTheme.TextMuted,
                                        modifier = Modifier.size(12.dp),
                                    )
                                    SubLine(boxName, NewTheme.TextMuted)
                                }
                            } else {
                                val meta = listOfNotNull(projectName.ifBlank { null }, branch).joinToString(" · ")
                                if (meta.isNotBlank()) {
                                    SubLine(meta, NewTheme.TextMuted)
                                }
                            }
                        }
                    }
                }
            }

            val ts = if (session.updated_at > 0) session.updated_at else session.created_at
            Text(shortRelative(ts), color = NewTheme.TextMuted, fontSize = 12.sp)
        }
    }
}

// Settling moves the row to another section, so the row's own scope is
// cancelled before the server answers; these run on the app's scope instead.
private fun toggleRead(session: SessionListItem) {
    AppContainer.actionScope.launch {
        try {
            when (readAction(session)) {
                ReadAction.MarkRead -> AppContainer.sessionRepository.markSessionRead(session.id)
                ReadAction.MarkUnread -> AppContainer.sessionRepository.markSessionUnread(session.id)
                null -> Unit
            }
        } catch (e: Exception) {
            confirmAlert("Failed", e.message ?: "Unable to update read state.")
        }
    }
}

private fun settle(session: SessionListItem) {
    val settled = (session.settled_at ?: 0L) <= 0
    AppContainer.actionScope.launch {
        try {
            withContext(Dispatchers.IO) {
                AppContainer.sessionRepository.settleSession(session.id, settled)
            }
        } catch (e: Exception) {
            confirmAlert("Failed", e.message ?: "Unable to settle chat.")
        }
    }
}

@Composable
private fun SwipeBackground(
    direction: SwipeToDismissBoxValue,
    readAction: ReadAction?,
    isSettled: Boolean,
) {
    val fromStart = direction == SwipeToDismissBoxValue.StartToEnd
    val color = if (fromStart) NewTheme.Accent else NewTheme.TextMuted
    val icon =
        when {
            fromStart && readAction == ReadAction.MarkUnread -> TablerIcons.Outline.Mail
            fromStart -> TablerIcons.Outline.MailOpened
            isSettled -> TablerIcons.Outline.Refresh
            else -> TablerIcons.Outline.Check
        }
    val label =
        when {
            fromStart && readAction == ReadAction.MarkUnread -> "Unread"
            fromStart -> "Read"
            isSettled -> "Active"
            else -> "Settle"
        }
    Box(
        modifier =
            Modifier
                .fillMaxSize()
                .clip(RoundedCornerShape(NewTheme.FieldRadius))
                .background(color)
                .padding(horizontal = 20.dp),
        contentAlignment = if (fromStart) Alignment.CenterStart else Alignment.CenterEnd,
    ) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            if (!fromStart) Text(label, color = NewTheme.TextPrimary, fontSize = 14.sp, fontWeight = FontWeight.SemiBold)
            Icon(icon, contentDescription = label, tint = NewTheme.TextPrimary, modifier = Modifier.size(20.dp))
            if (fromStart) Text(label, color = NewTheme.TextPrimary, fontSize = 14.sp, fontWeight = FontWeight.SemiBold)
        }
    }
}

/** The unread dot follows the server's row state, not the cached run status. */
internal fun showsUnreadDot(session: SessionListItem): Boolean = SessionRowStatus.fromValue(session.row_status) == SessionRowStatus.Unread

private fun shortRelative(ts: Long): String {
    if (ts <= 0) return ""
    return formatRelativeTime(ts).replace(" ago", "").replace("just now", "now")
}

@Composable
private fun SubLine(
    text: String,
    color: androidx.compose.ui.graphics.Color,
) {
    Text(
        text,
        color = color,
        fontSize = 12.sp,
        fontFamily = ConsoleMonoFamily,
        maxLines = 1,
        overflow = TextOverflow.Ellipsis,
    )
}

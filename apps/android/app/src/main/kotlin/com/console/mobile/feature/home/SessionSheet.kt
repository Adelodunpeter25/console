package com.console.mobile.feature.home

import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.console.mobile.AppContainer
import com.console.mobile.data.model.SessionReadAction
import com.console.mobile.data.model.UpdateSessionDto
import com.console.mobile.ui.components.ConfirmButton
import com.console.mobile.ui.components.common.new.ActionButton
import com.console.mobile.ui.components.common.new.ActionButtonKind
import com.console.mobile.ui.components.common.new.ActionRow
import com.console.mobile.ui.components.common.new.BaseSheet
import com.console.mobile.ui.components.common.new.SectionCard
import com.console.mobile.ui.components.common.new.SectionDivider
import com.console.mobile.ui.components.common.new.TextInput
import com.console.mobile.ui.components.confirmAlert
import com.console.mobile.ui.theme.NewTheme
import console.v1.SessionListItem
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.filled.Pin
import io.github.lyxnx.compose.ui.tablericons.outline.ArrowRight
import io.github.lyxnx.compose.ui.tablericons.outline.Check
import io.github.lyxnx.compose.ui.tablericons.outline.Clock
import io.github.lyxnx.compose.ui.tablericons.outline.Edit
import io.github.lyxnx.compose.ui.tablericons.outline.Mail
import io.github.lyxnx.compose.ui.tablericons.outline.MailOpened
import io.github.lyxnx.compose.ui.tablericons.outline.Pin
import io.github.lyxnx.compose.ui.tablericons.outline.Refresh
import io.github.lyxnx.compose.ui.tablericons.outline.Trash
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** The read-state entry a chat's sheet offers. */
internal enum class ReadAction { MarkRead, MarkUnread }

/** The server says whether a read toggle applies; no read_action means no entry. */
internal fun readAction(session: SessionListItem): ReadAction? =
    when (SessionReadAction.fromValue(session.read_action)) {
        SessionReadAction.MarkRead -> ReadAction.MarkRead
        SessionReadAction.MarkUnread -> ReadAction.MarkUnread
        null -> null
    }

/** The long-press actions sheet: mark read/unread, rename, pin/unpin, settle/unsettle, move, delete. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun SessionActionsSheet(
    session: SessionListItem,
    onDismiss: () -> Unit,
) {
    var renameOpen by remember(session.id) { mutableStateOf(false) }
    var snoozeOpen by remember(session.id) { mutableStateOf(false) }
    val isSnoozed = (session.snoozed_until ?: 0L) > System.currentTimeMillis()
    val isPinned = (session.pinned_at ?: 0L) > 0
    val isSettled = (session.settled_at ?: 0L) > 0
    val moves by AppContainer.chatMoves.state.collectAsStateWithLifecycle()
    val serverId = AppContainer.chatServerRouter.serverIdFor(session.id)
    // The feature can be switched on or off at any time.
    LaunchedEffect(serverId) { serverId?.let(AppContainer.chatMoves::refresh) }
    BaseSheet(onDismiss = onDismiss) {
        SectionCard {
            when (readAction(session)) {
                ReadAction.MarkRead -> {
                    ActionRow(icon = TablerIcons.Outline.MailOpened, title = "Mark as read") {
                        val target = session
                        onDismiss()
                        AppContainer.actionScope.launch {
                            AppContainer.sessionRepository.markSessionRead(target.id)
                        }
                    }
                    SectionDivider()
                }

                ReadAction.MarkUnread -> {
                    ActionRow(icon = TablerIcons.Outline.Mail, title = "Mark as unread") {
                        val target = session
                        onDismiss()
                        AppContainer.actionScope.launch {
                            try {
                                AppContainer.sessionRepository.markSessionUnread(target.id)
                            } catch (e: Exception) {
                                confirmAlert("Failed", e.message ?: "Unable to mark as unread.")
                            }
                        }
                    }
                    SectionDivider()
                }

                null -> {
                    Unit
                }
            }
            ActionRow(
                icon = if (isPinned) TablerIcons.Filled.Pin else TablerIcons.Outline.Pin,
                title = if (isPinned) "Unpin" else "Pin",
            ) {
                val target = session
                onDismiss()
                AppContainer.actionScope.launch {
                    try {
                        withContext(Dispatchers.IO) {
                            AppContainer.sessionRepository.updateSession(
                                target.id,
                                UpdateSessionDto(pinned = !isPinned),
                            )
                        }
                    } catch (e: Exception) {
                        confirmAlert("Failed", e.message ?: "Unable to update pin.")
                    }
                }
            }
            SectionDivider()
            ActionRow(icon = TablerIcons.Outline.Edit, title = "Rename") { renameOpen = true }
            SectionDivider()
            ActionRow(
                icon = if (isSettled) TablerIcons.Outline.Refresh else TablerIcons.Outline.Check,
                title = if (isSettled) "Move to Active" else "Settle",
            ) {
                val target = session
                val targetSettled = !isSettled
                onDismiss()
                AppContainer.actionScope.launch {
                    try {
                        withContext(Dispatchers.IO) {
                            AppContainer.sessionRepository.settleSession(target.id, targetSettled)
                        }
                    } catch (e: Exception) {
                        confirmAlert("Failed", e.message ?: "Unable to settle chat.")
                    }
                }
            }
            if (!isSettled) {
                SectionDivider()
                if (isSnoozed) {
                    ActionRow(icon = TablerIcons.Outline.Clock, title = "Unsnooze") {
                        val target = session
                        onDismiss()
                        AppContainer.actionScope.launch {
                            try {
                                AppContainer.sessionRepository.unsnoozeSession(target.id)
                            } catch (e: Exception) {
                                confirmAlert("Failed", e.message ?: "Unable to unsnooze chat.")
                            }
                        }
                    }
                } else {
                    ActionRow(icon = TablerIcons.Outline.Clock, title = "Snooze for") { snoozeOpen = true }
                }
            }
            if (moves.canOffer(serverId, session.id)) {
                SectionDivider()
                ActionRow(icon = TablerIcons.Outline.ArrowRight, title = "Move to another server") {
                    onDismiss()
                    AppContainer.chatMoves.openSheet(session.id)
                }
            }
            SectionDivider()
            ActionRow(icon = TablerIcons.Outline.Trash, title = "Delete", tint = NewTheme.Danger) {
                onDismiss()
                confirmAlert(
                    "Delete Chat",
                    "Are you sure you want to delete \"${session.title}\"?",
                    listOf(
                        ConfirmButton("Cancel", cancel = true),
                        ConfirmButton("Delete", destructive = true, onPress = {
                            AppContainer.actionScope.launch {
                                try {
                                    withContext(Dispatchers.IO) { AppContainer.sessionRepository.deleteSession(session.id) }
                                } catch (e: Exception) {
                                    confirmAlert("Failed", e.message ?: "Unable to delete chat.")
                                }
                            }
                        }),
                    ),
                )
            }
        }
    }
    if (renameOpen) {
        var renameValue by remember(session.id) { mutableStateOf(session.title) }
        val focusRequester = remember { FocusRequester() }
        LaunchedEffect(Unit) { focusRequester.requestFocus() }
        // A sheet inside the sheet: renaming is a one-field form, so it gets the
        // same field + primary button as every other form instead of a system dialog.
        BaseSheet(onDismiss = { renameOpen = false }, title = "Rename chat") {
            TextInput("Title", renameValue, { renameValue = it }, "Chat title", focusRequester = focusRequester)
            ActionButton(
                text = "Save",
                onClick = {
                    renameOpen = false
                    onDismiss()
                    AppContainer.actionScope.launch {
                        try {
                            withContext(Dispatchers.IO) {
                                AppContainer.sessionRepository.updateSession(
                                    session.id,
                                    UpdateSessionDto(title = renameValue.trim().ifBlank { session.title }),
                                )
                            }
                        } catch (e: Exception) {
                            confirmAlert("Failed", e.message ?: "Unable to rename chat.")
                        }
                    }
                },
                kind = ActionButtonKind.Primary,
                enabled = renameValue.isNotBlank(),
                modifier = Modifier.fillMaxWidth().padding(top = 24.dp),
            )
        }
    }

    if (snoozeOpen) {
        SnoozeSheet(session = session, onDismiss = { snoozeOpen = false }, onDone = {
            snoozeOpen = false
            onDismiss()
        })
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun SnoozeSheet(
    session: SessionListItem,
    onDismiss: () -> Unit,
    onDone: () -> Unit,
) {
    var showDate by remember { mutableStateOf(false) }
    var pickedDateMs by remember { mutableStateOf<Long?>(null) }

    fun apply(untilMs: Long) {
        onDone()
        AppContainer.actionScope.launch {
            try {
                AppContainer.sessionRepository.snoozeSession(session.id, untilMs)
            } catch (e: Exception) {
                confirmAlert("Failed", e.message ?: "Unable to snooze chat.")
            }
        }
    }
    BaseSheet(onDismiss = onDismiss, title = "Snooze for") {
        SectionCard {
            val cal = java.util.Calendar.getInstance()

            fun at(
                daysAhead: Int,
                hour: Int,
            ): Long {
                val c = java.util.Calendar.getInstance()
                c.timeInMillis = System.currentTimeMillis() + daysAhead * 86_400_000L
                c.set(java.util.Calendar.HOUR_OF_DAY, hour)
                c.set(java.util.Calendar.MINUTE, 0)
                c.set(java.util.Calendar.SECOND, 0)
                return c.timeInMillis
            }
            ActionRow(icon = TablerIcons.Outline.Clock, title = "30 minutes") { apply(System.currentTimeMillis() + 30 * 60_000L) }
            SectionDivider()
            ActionRow(icon = TablerIcons.Outline.Clock, title = "1 hour") { apply(System.currentTimeMillis() + 3_600_000L) }
            SectionDivider()
            ActionRow(icon = TablerIcons.Outline.Clock, title = "3 hours") { apply(System.currentTimeMillis() + 3 * 3_600_000L) }
            SectionDivider()
            ActionRow(icon = TablerIcons.Outline.Clock, title = "Tomorrow, 9:00 AM") { apply(at(1, 9)) }
            SectionDivider()
            ActionRow(icon = TablerIcons.Outline.Clock, title = "Custom…") { showDate = true }
        }
    }
    if (showDate) {
        val dateState = androidx.compose.material3.rememberDatePickerState(initialSelectedDateMillis = System.currentTimeMillis())
        androidx.compose.material3.DatePickerDialog(
            onDismissRequest = { showDate = false },
            confirmButton = {
                androidx.compose.material3.TextButton(onClick = {
                    val d = dateState.selectedDateMillis ?: System.currentTimeMillis()
                    pickedDateMs = d
                    showDate = false
                }) { androidx.compose.material3.Text("Next") }
            },
            dismissButton = { androidx.compose.material3.TextButton(onClick = { showDate = false }) { androidx.compose.material3.Text("Cancel") } },
        ) { androidx.compose.material3.DatePicker(state = dateState) }
    }
    val picked = pickedDateMs
    if (picked != null) {
        val timeState = androidx.compose.material3.rememberTimePickerState(initialHour = 9, initialMinute = 0, is24Hour = false)
        androidx.compose.material3.AlertDialog(
            onDismissRequest = { pickedDateMs = null },
            confirmButton = {
                androidx.compose.material3.TextButton(onClick = {
                    val c = java.util.Calendar.getInstance(java.util.TimeZone.getTimeZone("UTC"))
                    c.timeInMillis = picked
                    val utc = java.util.Calendar.getInstance(java.util.TimeZone.getTimeZone("UTC"))
                    utc.timeInMillis = picked
                    val y = utc.get(java.util.Calendar.YEAR)
                    val mo = utc.get(java.util.Calendar.MONTH)
                    val da = utc.get(java.util.Calendar.DAY_OF_MONTH)
                    val local = java.util.Calendar.getInstance()
                    local.set(y, mo, da, timeState.hour, timeState.minute, 0)
                    local.set(java.util.Calendar.MILLISECOND, 0)
                    pickedDateMs = null
                    apply(local.timeInMillis)
                }) { androidx.compose.material3.Text("Snooze") }
            },
            dismissButton = { androidx.compose.material3.TextButton(onClick = { pickedDateMs = null }) { androidx.compose.material3.Text("Cancel") } },
            title = { androidx.compose.material3.Text("Pick a time") },
            text = { androidx.compose.material3.TimePicker(state = timeState) },
        )
    }
}

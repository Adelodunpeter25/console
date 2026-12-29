package com.console.mobile.feature.settings

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.console.mobile.AppContainer
import com.console.mobile.data.account.AccountServer
import com.console.mobile.data.api.ApiException
import com.console.mobile.data.api.ServerUpdate
import com.console.mobile.ui.components.ConfirmButton
import com.console.mobile.ui.components.common.new.ActionButton
import com.console.mobile.ui.components.common.new.ActionButtonKind
import com.console.mobile.ui.components.common.new.BaseSheet
import com.console.mobile.ui.components.common.new.PageBottomPadding
import com.console.mobile.ui.components.common.new.PageHeader
import com.console.mobile.ui.components.common.new.PageHeaderHeight
import com.console.mobile.ui.components.common.new.ProvideHazeState
import com.console.mobile.ui.components.common.new.Section
import com.console.mobile.ui.components.common.new.SectionCard
import com.console.mobile.ui.components.common.new.SectionDivider
import com.console.mobile.ui.components.common.new.TextInput
import com.console.mobile.ui.components.common.new.TintPill
import com.console.mobile.ui.components.confirmAlert
import com.console.mobile.ui.theme.ConsoleMonoFamily
import com.console.mobile.ui.theme.NewTheme
import dev.chrisbanes.haze.hazeSource
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import java.text.DateFormat
import java.util.Date

/** One server on the account: its facts, plus rename and remove. */
@Composable
fun ServerDetails(
    server: AccountServer,
    online: Boolean?,
    onBack: () -> Unit,
    onChanged: () -> Unit,
) {
    val scope = rememberCoroutineScope()
    var renaming by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    var update by remember(server.id) { mutableStateOf<ServerUpdate?>(null) }
    var checking by remember(server.id) { mutableStateOf(false) }

    fun checkForUpdate(apply: Boolean) {
        val api = AppContainer.accountSync.connectionId(server)?.let(AppContainer.settingsServers::api) ?: return
        checking = true
        error = null
        scope.launch {
            try {
                update = api.serverUpdate(apply)
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                error =
                    if ((e as? ApiException)?.code == "404") {
                        "Run console upgrade on this server once to update it from here."
                    } else {
                        e.message ?: "Could not check for updates."
                    }
            } finally {
                checking = false
            }
        }
    }

    ProvideHazeState { hazeState ->
        Box(Modifier.fillMaxSize().background(NewTheme.Background)) {
            Column(
                Modifier
                    .fillMaxSize()
                    .hazeSource(state = hazeState)
                    .verticalScroll(rememberScrollState())
                    .padding(horizontal = 16.dp)
                    .padding(top = PageHeaderHeight, bottom = PageBottomPadding),
            ) {
                Section("Server") {
                    SectionCard {
                        Fact("Name", server.name)
                        SectionDivider()
                        Row(Modifier.fillMaxWidth().padding(horizontal = 18.dp, vertical = 14.dp), verticalAlignment = Alignment.CenterVertically) {
                            Text("Status", color = NewTheme.TextSecondary, fontSize = 14.sp, modifier = Modifier.weight(1f))
                            when (online) {
                                true -> TintPill("Online", NewTheme.Success)
                                false -> TintPill("Offline", NewTheme.TextSecondary)
                                null -> TintPill("Checking", NewTheme.TextMuted)
                            }
                        }
                        SectionDivider()
                        Fact("Platform", server.platform.ifBlank { "Unknown" })
                        SectionDivider()
                        Fact("Build", server.version.ifBlank { "Unknown" }, mono = true)
                        if (online == false && server.lastHeartbeatAt != null) {
                            SectionDivider()
                            Fact("Last seen", DateFormat.getDateTimeInstance(DateFormat.MEDIUM, DateFormat.SHORT).format(Date(server.lastHeartbeatAt)))
                        }
                    }
                }
                error?.let { Text(it, color = NewTheme.Danger, fontSize = 13.sp, modifier = Modifier.padding(top = 8.dp, start = 4.dp)) }

                ServerInternet(server, online)
                ServerRemoteAccess(server, online)

                val available = update?.state == "available"
                ActionButton(
                    text =
                        when {
                            checking -> "Checking…"
                            available -> "Update"
                            update?.state == "updating" -> "Check again"
                            else -> "Check for updates"
                        },
                    onClick = { checkForUpdate(apply = available) },
                    kind = if (available) ActionButtonKind.Primary else ActionButtonKind.Secondary,
                    surface = NewTheme.Raised,
                    enabled = online == true && !checking,
                    modifier = Modifier.fillMaxWidth().padding(top = 24.dp),
                )
                val note =
                    when (update?.state) {
                        "up_to_date" -> "Up to date"
                        "available" -> "Build ${update?.latest} is available"
                        "updating" -> "Updates when idle"
                        "disabled" -> "Updates are turned off on this server"
                        "failed" -> "The latest build failed on this server"
                        "unknown" -> "Could not check for updates"
                        else -> null
                    }
                note?.let { Text(it, color = NewTheme.TextSecondary, fontSize = 13.sp, modifier = Modifier.padding(top = 8.dp, start = 4.dp)) }

                Row(Modifier.padding(top = 24.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    ActionButton("Rename", { renaming = true }, surface = NewTheme.Raised, modifier = Modifier.weight(1f))
                    ActionButton(
                        "Remove",
                        {
                            confirmAlert(
                                "Remove ${server.name}?",
                                "It stops accepting this account. Run console login on it to add it again.",
                                listOf(
                                    ConfirmButton("Cancel", cancel = true),
                                    ConfirmButton("Remove", destructive = true) {
                                        AppContainer.actionScope.launch {
                                            runCatching { AppContainer.accountRepository.revokeServer(server.id) }.onFailure { error = it.message }
                                            onChanged()
                                            if (scope.isActive) onBack()
                                        }
                                    },
                                ),
                            )
                        },
                        kind = ActionButtonKind.Danger,
                        surface = NewTheme.Raised,
                        modifier = Modifier.weight(1f),
                    )
                }
            }
            PageHeader(title = server.name, blurred = true, onBack = onBack, modifier = Modifier.align(Alignment.TopCenter))
        }
    }

    if (renaming) {
        var value by remember(server.id) { mutableStateOf(server.name) }
        val focusRequester = remember { FocusRequester() }
        LaunchedEffect(Unit) { focusRequester.requestFocus() }
        BaseSheet(onDismiss = { renaming = false }, title = "Rename server") {
            TextInput("Name", value, { value = it }, "Server name", focusRequester = focusRequester)
            ActionButton(
                text = "Save",
                onClick = {
                    val name = value.trim()
                    renaming = false
                    AppContainer.actionScope.launch {
                        runCatching { AppContainer.accountSync.rename(server.id, name) }.onFailure { error = it.message }
                        onChanged()
                    }
                },
                kind = ActionButtonKind.Primary,
                enabled = value.isNotBlank(),
                modifier = Modifier.fillMaxWidth().padding(top = 24.dp),
            )
        }
    }
}

@Composable
private fun Fact(
    label: String,
    value: String,
    mono: Boolean = false,
) {
    Row(Modifier.fillMaxWidth().padding(horizontal = 18.dp, vertical = 14.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(label, color = NewTheme.TextSecondary, fontSize = 14.sp, modifier = Modifier.weight(1f))
        Text(
            value,
            color = NewTheme.TextPrimary,
            fontSize = 14.sp,
            fontWeight = FontWeight.Medium,
            fontFamily = if (mono) ConsoleMonoFamily else null,
        )
    }
}

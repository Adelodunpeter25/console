package com.console.mobile.feature.settings

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.widget.Toast
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.platform.LocalContext
import com.console.mobile.ui.components.common.new.BaseSheet
import com.console.mobile.ui.components.common.new.TextInput
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Text
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.console.mobile.AppContainer
import com.console.mobile.data.account.AccountServer
import com.console.mobile.data.account.EnrollCode
import com.console.mobile.data.account.PendingEnrollment
import com.console.mobile.ui.components.ConfirmButton
import com.console.mobile.ui.components.common.new.ActionButton
import com.console.mobile.ui.components.common.new.ActionButtonKind
import com.console.mobile.ui.components.common.new.InlineEmptyState
import com.console.mobile.ui.components.common.new.PageBottomPadding
import com.console.mobile.ui.components.common.new.PageHeader
import com.console.mobile.ui.components.common.new.PageHeaderHeight
import com.console.mobile.ui.components.common.new.ProvideHazeState
import com.console.mobile.ui.components.common.new.Section
import com.console.mobile.ui.components.common.new.SectionCard
import com.console.mobile.ui.components.common.new.SectionDivider
import com.console.mobile.ui.components.common.new.TintPill
import com.console.mobile.ui.components.confirmAlert
import com.console.mobile.ui.theme.ConsoleMonoFamily
import com.console.mobile.ui.theme.NewTheme
import dev.chrisbanes.haze.hazeSource
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.launch
import java.text.DateFormat
import java.util.Date

/** Live answer from a direct check of one server; null while it is being checked. */
private typealias Online = Map<String, Boolean?>

/**
 * The Console account: who is signed in, machines waiting for approval, the
 * servers on the account with a live online check, and one-time codes for
 * adding a server by hand.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun AccountSettings(onBack: () -> Unit) {
    val repo = AppContainer.accountRepository
    val session by repo.session.collectAsStateWithLifecycle()
    val servers by repo.servers.collectAsStateWithLifecycle()
    var pending by remember { mutableStateOf<List<PendingEnrollment>>(emptyList()) }
    var online by remember { mutableStateOf<Online>(emptyMap()) }
    var code by remember { mutableStateOf<EnrollCode?>(null) }
    var refreshing by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    var renaming by remember { mutableStateOf<AccountServer?>(null) }
    val scope = rememberCoroutineScope()
    val context = LocalContext.current

    fun refresh() {
        if (refreshing) return
        refreshing = true
        error = null
        scope.launch {
            try {
                val list = repo.refreshServers()
                runCatching { AppContainer.syncAccountServers() }
                pending = runCatching { repo.pendingEnrollments() }.getOrDefault(pending)
                online = list.associate { it.id to null }
                // The control plane only knows the last check-in, so ask each server itself.
                coroutineScope {
                    list
                        .map { s -> async { s.id to repo.isOnline(s) } }
                        .awaitAll()
                        .forEach { (id, up) -> online = online + (id to up) }
                }
            } catch (e: Exception) {
                error = e.message ?: "Could not refresh."
            } finally {
                refreshing = false
            }
        }
    }

    LaunchedEffect(Unit) { refresh() }

    renaming?.let { target ->
        var value by remember(target.id) { mutableStateOf(target.name) }
        val focusRequester = remember { FocusRequester() }
        LaunchedEffect(Unit) { focusRequester.requestFocus() }
        BaseSheet(onDismiss = { renaming = null }, title = "Rename server") {
            TextInput("Name", value, { value = it }, "Server name", focusRequester = focusRequester)
            ActionButton(
                text = "Save",
                onClick = {
                    val name = value.trim()
                    renaming = null
                    scope.launch {
                        runCatching { AppContainer.renameAccountServer(target.id, name) }.onFailure { error = it.message }
                        refresh()
                    }
                },
                kind = ActionButtonKind.Primary,
                enabled = value.isNotBlank(),
                modifier = Modifier.fillMaxWidth().padding(top = 24.dp),
            )
        }
    }

    ProvideHazeState { hazeState ->
        Box(modifier = Modifier.fillMaxSize().background(NewTheme.Background)) {
            PullToRefreshBox(isRefreshing = refreshing, onRefresh = ::refresh, modifier = Modifier.fillMaxSize()) {
                Column(
                    modifier =
                        Modifier
                            .fillMaxSize()
                            .hazeSource(state = hazeState)
                            .verticalScroll(rememberScrollState())
                            .padding(horizontal = 16.dp)
                            .padding(top = PageHeaderHeight, bottom = PageBottomPadding),
                ) {
                    Section("Signed in") {
                        SectionCard {
                            Column(Modifier.padding(horizontal = 18.dp, vertical = 14.dp)) {
                                Text(session?.profile?.displayName.orEmpty(), color = NewTheme.TextPrimary, fontSize = 17.sp, fontWeight = FontWeight.SemiBold)
                                Text(session?.profile?.email.orEmpty(), color = NewTheme.TextSecondary, fontSize = 14.sp, modifier = Modifier.padding(top = 2.dp))
                            }
                        }
                    }
                    error?.let { Text(it, color = NewTheme.Danger, fontSize = 13.sp, modifier = Modifier.padding(top = 8.dp, start = 4.dp)) }

                    if (pending.isNotEmpty()) {
                        Section("Waiting for approval") {
                            SectionCard {
                                pending.forEachIndexed { i, p ->
                                    if (i > 0) SectionDivider()
                                    PendingRow(p, onDone = { approve ->
                                        scope.launch {
                                            runCatching { repo.resolveEnrollment(p.id, approve) }
                                                .onFailure { error = it.message }
                                            refresh()
                                        }
                                    })
                                }
                            }
                        }
                    }

                    Section("Servers") {
                        SectionCard {
                            if (servers.isEmpty()) {
                                InlineEmptyState(
                                    title = if (refreshing) "Loading…" else "No servers yet",
                                    description = "Create a code below, then run  console login --code  on the machine.",
                                )
                            }
                            servers.forEachIndexed { i, s ->
                                if (i > 0) SectionDivider()
                                ServerRow(
                                    server = s,
                                    online = online[s.id],
                                    onRename = { renaming = s },
                                    onRemove = {
                                        confirmAlert(
                                            "Remove ${s.name}?",
                                            "It stops accepting this account. Run console login on it to add it again.",
                                            listOf(
                                                ConfirmButton("Cancel", cancel = true),
                                                ConfirmButton("Remove", destructive = true) {
                                                    scope.launch {
                                                        runCatching { repo.revokeServer(s.id) }.onFailure { error = it.message }
                                                        refresh()
                                                    }
                                                },
                                            ),
                                        )
                                    },
                                )
                            }
                        }
                    }

                    Section("Add a server") {
                        val c = code
                        if (c == null) {
                            ActionButton(
                                text = "Create one-time code",
                                onClick = {
                                    scope.launch {
                                        runCatching { repo.createEnrollCode() }
                                            .onSuccess { code = it }
                                            .onFailure { error = it.message }
                                    }
                                },
                                kind = ActionButtonKind.Primary,
                                modifier = Modifier.fillMaxWidth(),
                            )
                        } else {
                            SectionCard {
                                // Tapping anywhere on the card copies the code to run on the machine.
                                Column(
                                    Modifier
                                        .fillMaxWidth()
                                        .clickable {
                                            val cm = context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
                                            cm.setPrimaryClip(ClipData.newPlainText("console", c.code))
                                            Toast.makeText(context, "Code copied", Toast.LENGTH_SHORT).show()
                                        }.padding(18.dp),
                                    horizontalAlignment = Alignment.CenterHorizontally,
                                ) {
                                    Text(c.code, color = NewTheme.TextPrimary, fontSize = 30.sp, fontWeight = FontWeight.Bold, fontFamily = ConsoleMonoFamily)
                                    Text(
                                        "On the machine run  console login --code ${c.code}",
                                        color = NewTheme.TextSecondary,
                                        fontSize = 13.sp,
                                        modifier = Modifier.padding(top = 8.dp),
                                    )
                                    Text("Tap to copy", color = NewTheme.TextMuted, fontSize = 12.sp, modifier = Modifier.padding(top = 4.dp))
                                    Text(
                                        "Works once and expires at ${DateFormat.getTimeInstance(DateFormat.SHORT).format(Date(c.expiresAt))}.",
                                        color = NewTheme.TextMuted,
                                        fontSize = 12.sp,
                                        modifier = Modifier.padding(top = 4.dp),
                                    )
                                }
                            }
                        }
                    }

                    ActionButton(
                        text = "Sign out",
                        onClick = {
                            confirmAlert(
                                "Sign out?",
                                "This device forgets your account and its servers.",
                                listOf(
                                    ConfirmButton("Cancel", cancel = true),
                                    ConfirmButton("Sign out", destructive = true) { scope.launch { AppContainer.signOutOfAccount() } },
                                ),
                            )
                        },
                        kind = ActionButtonKind.Danger,
                        surface = NewTheme.Raised,
                        modifier = Modifier.fillMaxWidth().padding(top = 24.dp),
                    )
                }
            }
            PageHeader(
                title = "Account",
                blurred = true,
                onBack = onBack,
                modifier = Modifier.align(Alignment.TopCenter),
            )
        }
    }
}

@Composable
private fun PendingRow(
    p: PendingEnrollment,
    onDone: (approve: Boolean) -> Unit,
) {
    Column(Modifier.fillMaxWidth().padding(18.dp)) {
        Text(p.machineName, color = NewTheme.TextPrimary, fontSize = 16.sp, fontWeight = FontWeight.SemiBold)
        Text(
            listOf(p.platform, p.ip).filter { it.isNotBlank() }.joinToString(" · "),
            color = NewTheme.TextSecondary,
            fontSize = 13.sp,
            modifier = Modifier.padding(top = 2.dp),
        )
        Row(Modifier.padding(top = 10.dp), verticalAlignment = Alignment.CenterVertically) {
            Text("Check code", color = NewTheme.TextMuted, fontSize = 13.sp)
            Text(p.checkCode, color = NewTheme.TextPrimary, fontSize = 18.sp, fontWeight = FontWeight.Bold, fontFamily = ConsoleMonoFamily, modifier = Modifier.padding(start = 10.dp))
        }
        Text("Approve only if this matches the code on the machine.", color = NewTheme.TextMuted, fontSize = 12.sp, modifier = Modifier.padding(top = 4.dp))
        Row(Modifier.padding(top = 12.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            ActionButton("Approve", { onDone(true) }, kind = ActionButtonKind.Primary, compact = true)
            ActionButton("Decline", { onDone(false) }, compact = true, surface = NewTheme.Raised)
        }
    }
}

@Composable
private fun ServerRow(
    server: AccountServer,
    online: Boolean?,
    onRename: () -> Unit,
    onRemove: () -> Unit,
) {
    Column(Modifier.fillMaxWidth().padding(horizontal = 18.dp, vertical = 14.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text(server.name, color = NewTheme.TextPrimary, fontSize = 16.sp, fontWeight = FontWeight.SemiBold)
                Text(
                    listOf(server.platform, server.version.takeIf { it.isNotBlank() }?.let { "v$it" }).filterNotNull().filter { it.isNotBlank() }.joinToString(" · "),
                    color = NewTheme.TextSecondary,
                    fontSize = 13.sp,
                    modifier = Modifier.padding(top = 2.dp),
                )
            }
            when (online) {
                true -> TintPill("Online", NewTheme.Success)
                false -> TintPill("Offline", NewTheme.TextSecondary)
                null -> TintPill("Checking", NewTheme.TextMuted)
            }
        }
        if (online == false && server.lastHeartbeatAt != null) {
            Text(
                "Last seen ${DateFormat.getDateTimeInstance(DateFormat.MEDIUM, DateFormat.SHORT).format(Date(server.lastHeartbeatAt))}",
                color = NewTheme.TextMuted,
                fontSize = 12.sp,
                modifier = Modifier.padding(top = 6.dp),
            )
        }
        Row(Modifier.padding(top = 10.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            ActionButton("Rename", onRename, compact = true, surface = NewTheme.Raised)
            ActionButton("Remove", onRemove, kind = ActionButtonKind.Danger, compact = true, surface = NewTheme.Raised)
        }
    }
}

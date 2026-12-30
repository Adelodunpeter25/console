package com.console.mobile.feature.settings

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.widget.Toast
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.material3.pulltorefresh.PullToRefreshDefaults
import androidx.compose.material3.pulltorefresh.rememberPullToRefreshState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.repeatOnLifecycle
import com.console.mobile.AppContainer
import com.console.mobile.core.util.formatTimeAgo
import com.console.mobile.data.account.AccountDevice
import com.console.mobile.data.account.AccountServer
import com.console.mobile.data.account.EnrollCode
import com.console.mobile.data.account.PendingEnrollment
import com.console.mobile.ui.components.ConfirmButton
import com.console.mobile.ui.components.common.new.ActionButton
import com.console.mobile.ui.components.common.new.ActionButtonKind
import com.console.mobile.ui.components.common.new.BaseSheet
import com.console.mobile.ui.components.common.new.InlineEmptyState
import com.console.mobile.ui.components.common.new.InlineTextInput
import com.console.mobile.ui.components.common.new.PageBottomPadding
import com.console.mobile.ui.components.common.new.PageHeader
import com.console.mobile.ui.components.common.new.PageHeaderHeight
import com.console.mobile.ui.components.common.new.ProvideHazeState
import com.console.mobile.ui.components.common.new.Section
import com.console.mobile.ui.components.common.new.SectionCard
import com.console.mobile.ui.components.common.new.SectionDivider
import com.console.mobile.ui.components.common.new.TextInput
import com.console.mobile.ui.components.confirmAlert
import com.console.mobile.ui.theme.ConsoleMonoFamily
import com.console.mobile.ui.theme.NewTheme
import dev.chrisbanes.haze.hazeSource
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.ChevronRight
import io.github.lyxnx.compose.ui.tablericons.outline.DeviceLaptop
import io.github.lyxnx.compose.ui.tablericons.outline.DeviceMobile
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import java.text.DateFormat
import java.util.Date

/** Live answer from a direct check of one server; null while it is being checked. */

/**
 * The Console account: who is signed in, machines waiting for approval, the
 * servers on the account with a live online check, and the signed-in devices.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun AccountSettings(
    onBack: () -> Unit,
    onOpenPrompts: () -> Unit,
) {
    val repo = AppContainer.accountRepository
    val session by repo.session.collectAsStateWithLifecycle()
    val servers by repo.servers.collectAsStateWithLifecycle()
    val overview by repo.overview.collectAsStateWithLifecycle()
    val pending = overview.pending
    val devices = overview.devices
    val online = overview.online
    var adding by remember { mutableStateOf(false) }
    var renaming by remember { mutableStateOf<AccountDevice?>(null) }
    var refreshing by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    var detail by remember { mutableStateOf<String?>(null) }
    var showSync by remember { mutableStateOf(false) }
    var job by remember { mutableStateOf<Job?>(null) }
    val scope = rememberCoroutineScope()
    val lifecycle = LocalLifecycleOwner.current.lifecycle

    // Quiet unless [showSpinner]; [force] skips the one-minute window.
    fun refresh(
        force: Boolean = false,
        showSpinner: Boolean = false,
    ) {
        if (showSpinner) refreshing = true
        if (!force && (job?.isActive == true || System.currentTimeMillis() - repo.overview.value.loadedAt < 60_000)) return
        job?.cancel()
        job =
            scope.launch {
                try {
                    val list = repo.refreshServers()
                    runCatching { AppContainer.accountSync.sync() }
                    val newPending = runCatching { repo.pendingEnrollments() }.getOrNull()
                    val newDevices = runCatching { repo.devices() }.getOrNull()
                    val newSkills = runCatching { repo.skills() }.getOrNull()
                    val newPrompts = runCatching { repo.prompts() }.getOrNull()
                    repo.overview.update { o ->
                        o.copy(
                            pending = newPending ?: o.pending,
                            devices = newDevices ?: o.devices,
                            skills = newSkills ?: o.skills,
                            prompts = newPrompts ?: o.prompts,
                            online = list.associate { it.id to o.online[it.id] },
                        )
                    }
                    // The control plane only knows the last check-in, so ask each server itself.
                    coroutineScope {
                        list.forEach { s ->
                            launch {
                                val up = repo.isOnline(s)
                                repo.overview.update { it.copy(online = it.online + (s.id to up)) }
                            }
                        }
                    }
                    error = null
                } catch (e: CancellationException) {
                    throw e
                } catch (e: Exception) {
                    error = e.message ?: "Could not refresh."
                }
                repo.overview.update { it.copy(loadedAt = System.currentTimeMillis()) }
                refreshing = false
            }
    }

    fun resolve(
        p: PendingEnrollment,
        approve: Boolean,
    ) {
        AppContainer.actionScope.launch {
            runCatching { repo.resolveEnrollment(p.id, approve) }
                .onSuccess { repo.overview.update { o -> o.copy(pending = o.pending.filterNot { it.id == p.id }) } }
                .onFailure { error = it.message }
            refresh(force = true)
        }
    }

    LaunchedEffect(Unit) {
        lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
            while (true) {
                refresh()
                delay(10_000)
            }
        }
    }
    // A change on the details page needs a fresh list, past the window above.

    if (showSync) {
        BackHandler { showSync = false }
        SyncPage(
            prompts = overview.prompts,
            skills = overview.skills,
            loading = overview.loadedAt == 0L,
            refreshing = refreshing,
            onRefresh = { refresh(force = true, showSpinner = true) },
            onBack = { showSync = false },
            onOpenPrompts = onOpenPrompts,
            onChanged = { refresh(force = true) },
        )
        return
    }

    val open = servers.firstOrNull { it.id == detail }
    if (open != null) {
        BackHandler { detail = null }
        ServerDetails(
            server = open,
            online = online[open.id],
            onBack = { detail = null },
            onChanged = { refresh(force = true) },
        )
        return
    }

    if (adding) {
        AddServerDialog(
            pending = pending,
            onPending = { list -> repo.overview.update { it.copy(pending = list) } },
            onResolve = ::resolve,
            onClose = {
                adding = false
                refresh(force = true)
            },
        )
    }

    renaming?.let { device ->
        var value by remember(device.id) { mutableStateOf(device.name) }
        val focusRequester = remember { FocusRequester() }
        LaunchedEffect(Unit) { focusRequester.requestFocus() }
        BaseSheet(onDismiss = { renaming = null }, title = "Rename device") {
            TextInput("Name", value, { value = it }, "Device name", focusRequester = focusRequester)
            ActionButton(
                text = "Save",
                onClick = {
                    val name = value.trim()
                    renaming = null
                    AppContainer.actionScope.launch {
                        runCatching { repo.renameDevice(device.id, name) }.onFailure { error = it.message }
                        refresh(force = true)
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
            val pullState = rememberPullToRefreshState()
            PullToRefreshBox(
                isRefreshing = refreshing,
                onRefresh = { refresh(force = true, showSpinner = true) },
                state = pullState,
                indicator = {
                    PullToRefreshDefaults.Indicator(
                        state = pullState,
                        isRefreshing = refreshing,
                        modifier = Modifier.align(Alignment.TopCenter).padding(top = PageHeaderHeight),
                    )
                },
                modifier = Modifier.fillMaxSize(),
            ) {
                Column(
                    modifier =
                        Modifier
                            .fillMaxSize()
                            .hazeSource(state = hazeState)
                            .verticalScroll(rememberScrollState())
                            .padding(horizontal = 16.dp)
                            .padding(top = PageHeaderHeight, bottom = PageBottomPadding),
                ) {
                    Profile(name = session?.profile?.displayName.orEmpty(), email = session?.profile?.email.orEmpty())
                    error?.let { Text(it, color = NewTheme.Danger, fontSize = 13.sp, modifier = Modifier.padding(top = 12.dp, start = 4.dp)) }

                    pending.forEach { p -> PendingCard(p, onDone = { approve -> resolve(p, approve) }) }

                    Section(
                        "Servers",
                        action = { QuietButton("Add server") { adding = true } },
                    ) {
                        if (servers.isEmpty()) {
                            InlineEmptyState(
                                title = if (overview.loadedAt == 0L) "Loading…" else "No servers yet",
                                description = "Tap Add server, then run the command on the machine.",
                            )
                        }
                        servers.forEachIndexed { i, s ->
                            if (i > 0) SectionDivider()
                            ServerRow(server = s, online = online[s.id], onClick = { detail = s.id })
                        }
                    }

                    val skillCount = overview.skills.skills.size
                    val promptCount = overview.prompts?.prompts?.size
                    val syncSummary =
                        listOfNotNull(
                            promptCount?.let { "$it ${if (it == 1) "prompt" else "prompts"}" },
                            "$skillCount ${if (skillCount == 1) "skill" else "skills"}",
                        ).joinToString(", ")
                    Section("Sync") {
                        Row(
                            Modifier.fillMaxWidth().clickable { showSync = true }.padding(horizontal = 18.dp, vertical = 14.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            RowText(
                                "Prompts and skills",
                                syncSummary,
                                modifier = Modifier.weight(1f),
                            )
                            Icon(TablerIcons.Outline.ChevronRight, contentDescription = null, tint = NewTheme.TextMuted, modifier = Modifier.size(20.dp))
                        }
                    }

                    if (devices.isNotEmpty()) {
                        val others = devices.any { !it.current }
                        Section(
                            "Signed-in devices",
                            action = {
                                if (others) {
                                    QuietButton("Sign out others") {
                                        confirmAlert(
                                            "Sign out other devices?",
                                            "Every other signed-in device is signed out.",
                                            listOf(
                                                ConfirmButton("Cancel", cancel = true),
                                                ConfirmButton("Sign out others", destructive = true) {
                                                    AppContainer.actionScope.launch {
                                                        runCatching { repo.revokeOtherDevices() }
                                                            .onFailure { error = it.message }
                                                        refresh(force = true)
                                                    }
                                                },
                                            ),
                                        )
                                    }
                                }
                            },
                        ) {
                            devices.sortedByDescending { it.current }.forEachIndexed { i, d ->
                                if (i > 0) SectionDivider()
                                DeviceRow(
                                    device = d,
                                    onRename = { renaming = d },
                                    onSignOut = {
                                        confirmAlert(
                                            "Sign out ${d.name}?",
                                            "It will be signed out of your account.",
                                            listOf(
                                                ConfirmButton("Cancel", cancel = true),
                                                ConfirmButton("Sign out", destructive = true) {
                                                    AppContainer.actionScope.launch {
                                                        runCatching { repo.revokeDevice(d.id) }
                                                            .onFailure { error = it.message }
                                                        refresh(force = true)
                                                    }
                                                },
                                            ),
                                        )
                                    },
                                )
                            }
                        }
                    }

                    Box(Modifier.fillMaxWidth().padding(top = 22.dp), contentAlignment = Alignment.Center) {
                        QuietButton("Sign out of Console", color = NewTheme.Danger) {
                            confirmAlert(
                                "Sign out?",
                                "This device forgets your account and its servers.",
                                listOf(
                                    ConfirmButton("Cancel", cancel = true),
                                    ConfirmButton("Sign out", destructive = true) { AppContainer.actionScope.launch { AppContainer.accountSync.signOut() } },
                                ),
                            )
                        }
                    }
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

/** A text-only button, so actions stay quieter than the rows they act on. */
@Composable
private fun QuietButton(
    text: String,
    color: Color = NewTheme.TextSecondary,
    onClick: () -> Unit,
) {
    Text(
        text,
        color = color,
        fontSize = 14.sp,
        fontWeight = FontWeight.Medium,
        modifier =
            Modifier
                .clip(RoundedCornerShape(NewTheme.ChipRadius))
                .clickable(onClick = onClick)
                .padding(horizontal = 8.dp, vertical = 6.dp),
    )
}

@Composable
private fun Profile(
    name: String,
    email: String,
) {
    val words = name.split(' ').filter { it.isNotBlank() }
    val initials = listOfNotNull(words.firstOrNull(), words.drop(1).lastOrNull()).joinToString("") { it.take(1) }.uppercase()
    Row(Modifier.fillMaxWidth().padding(horizontal = 4.dp, vertical = 12.dp), verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.size(44.dp).background(NewTheme.Raised, CircleShape), contentAlignment = Alignment.Center) {
            Text(initials, color = NewTheme.TextPrimary, fontSize = 15.sp, fontWeight = FontWeight.Medium)
        }
        RowText(name, email, titleSize = 18, modifier = Modifier.weight(1f).padding(start = 12.dp))
    }
}

/** A title over one quiet line, shared by every row on the page. */
@Composable
private fun RowText(
    title: String,
    line: String,
    modifier: Modifier = Modifier,
    lineColor: Color = NewTheme.TextSecondary,
    titleSize: Int = 16,
) {
    Column(modifier) {
        Text(title, color = NewTheme.TextPrimary, fontSize = titleSize.sp, fontWeight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis)
        Text(line, color = lineColor, fontSize = 13.sp, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.padding(top = 2.dp))
    }
}

@Composable
private fun DeviceRow(
    device: AccountDevice,
    onRename: () -> Unit,
    onSignOut: () -> Unit,
) {
    Row(Modifier.fillMaxWidth().padding(horizontal = 18.dp, vertical = 14.dp), verticalAlignment = Alignment.CenterVertically) {
        Icon(
            if (device.platform == "android" || device.platform == "ios") TablerIcons.Outline.DeviceMobile else TablerIcons.Outline.DeviceLaptop,
            contentDescription = null,
            tint = NewTheme.TextSecondary,
            modifier = Modifier.size(20.dp),
        )
        RowText(
            device.name,
            if (device.current) "This device" else "Last used " + formatTimeAgo(device.lastUsedAt),
            lineColor = if (device.current) NewTheme.Success else NewTheme.TextSecondary,
            modifier = Modifier.weight(1f).padding(start = 12.dp),
        )
        QuietButton("Rename", onClick = onRename)
        if (!device.current) QuietButton("Sign out", onClick = onSignOut)
    }
}

@Composable
private fun PendingCard(
    p: PendingEnrollment,
    onDone: (approve: Boolean) -> Unit,
) {
    SectionCard(
        Modifier
            .padding(top = 12.dp)
            .border(1.dp, NewTheme.Accent.copy(alpha = 0.45f), RoundedCornerShape(NewTheme.CardRadius)),
    ) {
        Column(Modifier.fillMaxWidth().padding(18.dp)) {
            Text("${p.machineName} wants to join", color = NewTheme.TextPrimary, fontSize = 16.sp, fontWeight = FontWeight.Medium)
            val source = listOf(p.platform, p.ip).filter { it.isNotBlank() }.joinToString(" · ")
            if (source.isNotEmpty()) Text(source, color = NewTheme.TextSecondary, fontSize = 13.sp, modifier = Modifier.padding(top = 2.dp))
            Text("Approve only if the machine shows this code.", color = NewTheme.TextSecondary, fontSize = 13.sp, modifier = Modifier.padding(top = 2.dp))
            Text(
                p.checkCode,
                color = NewTheme.TextPrimary,
                fontSize = 26.sp,
                fontWeight = FontWeight.Medium,
                fontFamily = ConsoleMonoFamily,
                letterSpacing = 3.sp,
                modifier = Modifier.padding(vertical = 14.dp),
            )
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                ActionButton("Approve", { onDone(true) }, kind = ActionButtonKind.Primary, compact = true)
                ActionButton("Decline", { onDone(false) }, compact = true, surface = NewTheme.Raised)
            }
        }
    }
}

/**
 * Add a server: a command with a one-time code that joins straight away, or a
 * plain sign-in on the machine that is approved here.
 */
@Composable
private fun AddServerDialog(
    pending: List<PendingEnrollment>,
    onPending: (List<PendingEnrollment>) -> Unit,
    onResolve: (PendingEnrollment, Boolean) -> Unit,
    onClose: () -> Unit,
) {
    val repo = AppContainer.accountRepository
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val servers by repo.servers.collectAsStateWithLifecycle()
    var name by remember { mutableStateOf("") }
    var code by remember { mutableStateOf<EnrollCode?>(null) }
    var error by remember { mutableStateOf<String?>(null) }
    var known by remember { mutableStateOf<Set<String>?>(null) }

    fun newCode() {
        code = null
        error = null
        scope.launch {
            runCatching { repo.createEnrollCode() }
                .onSuccess { code = it }
                .onFailure { error = it.message }
        }
    }

    LaunchedEffect(Unit) {
        newCode()
        while (true) {
            runCatching { repo.refreshServers() }.onSuccess { list ->
                val before = known
                if (before == null) {
                    known = list.map { it.id }.toSet()
                } else if (list.any { it.id !in before }) {
                    runCatching { AppContainer.accountSync.sync() }
                }
            }
            runCatching { repo.pendingEnrollments() }.onSuccess(onPending)
            delay(4_000)
        }
    }

    fun login(flag: String): String {
        // Pasted into an unknown shell, so only characters that are plain text
        // inside double quotes in all of them are kept.
        val safe = name.filter { it.isLetterOrDigit() || it in " ._-'(),&" }.trim()
        val quoted = if (safe.isEmpty()) "" else " --name \"$safe\""
        return "console login$flag$quoted"
    }
    val command = code?.let { login(" --code ${it.code}") }

    AlertDialog(
        onDismissRequest = onClose,
        containerColor = NewTheme.Card,
        shape = RoundedCornerShape(NewTheme.CardRadius),
        title = { Text("Add server", color = NewTheme.TextPrimary, fontSize = 18.sp, fontWeight = FontWeight.SemiBold) },
        confirmButton = { QuietButton("Done", onClick = onClose) },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                pending.forEach { p -> PendingCard(p, onDone = { approve -> onResolve(p, approve) }) }
                servers.filter { known?.contains(it.id) == false }.forEach {
                    Text("${it.name} was added", color = NewTheme.Success, fontSize = 13.sp)
                }
                InlineTextInput(name, { name = it }, "Name (optional)", maxLines = 1)
                Text("Run this on the new machine. It joins right away:", color = NewTheme.TextSecondary, fontSize = 13.sp)
                Text(
                    command ?: error ?: "Creating a code…",
                    color =
                        when {
                            command != null -> NewTheme.TextPrimary
                            error != null -> NewTheme.Danger
                            else -> NewTheme.TextMuted
                        },
                    fontSize = 13.sp,
                    fontFamily = ConsoleMonoFamily,
                    modifier =
                        Modifier
                            .fillMaxWidth()
                            .background(NewTheme.Output, RoundedCornerShape(12.dp))
                            .padding(12.dp),
                )
                code?.let {
                    Text(
                        "Works once and expires at ${DateFormat.getTimeInstance(DateFormat.SHORT).format(Date(it.expiresAt))}",
                        color = NewTheme.TextSecondary,
                        fontSize = 13.sp,
                    )
                }
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
                    QuietButton("New code", onClick = ::newCode)
                    if (command != null) {
                        QuietButton("Copy", color = NewTheme.TextPrimary) {
                            val cm = context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
                            cm.setPrimaryClip(ClipData.newPlainText("console", command))
                            Toast.makeText(context, "Command copied", Toast.LENGTH_SHORT).show()
                        }
                    }
                }
                SectionDivider()
                Text(
                    "Or run ${login("")} there and enter your account email. The machine then appears here for you to approve.",
                    color = NewTheme.TextSecondary,
                    fontSize = 13.sp,
                )
            }
        },
    )
}

@Composable
private fun ServerRow(
    server: AccountServer,
    online: Boolean?,
    onClick: () -> Unit,
) {
    val platform =
        when (server.platform) {
            "darwin" -> "macOS"
            "linux" -> "Linux"
            "windows" -> "Windows"
            else -> server.platform
        }
    val status =
        when (online) {
            true -> listOf("Online", platform).filter { it.isNotBlank() }.joinToString(", ")
            false -> "Offline" + server.lastHeartbeatAt?.let { ". Last seen ${formatTimeAgo(it)}" }.orEmpty()
            null -> "Checking…"
        }
    Row(
        Modifier.fillMaxWidth().clickable(onClick = onClick).padding(horizontal = 18.dp, vertical = 14.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(
            Modifier
                .size(8.dp)
                .background(
                    when (online) {
                        true -> NewTheme.Success
                        false -> NewTheme.TextMuted
                        null -> NewTheme.TextMuted.copy(alpha = 0.4f)
                    },
                    CircleShape,
                ),
        )
        RowText(server.name, status, modifier = Modifier.weight(1f).padding(horizontal = 12.dp))
        Icon(TablerIcons.Outline.ChevronRight, contentDescription = null, tint = NewTheme.TextMuted, modifier = Modifier.size(20.dp))
    }
}

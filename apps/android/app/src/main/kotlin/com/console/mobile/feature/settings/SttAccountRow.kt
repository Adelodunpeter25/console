package com.console.mobile.feature.settings

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.console.mobile.AppContainer
import com.console.mobile.data.store.collectFor
import com.console.mobile.ui.components.ConfirmButton
import com.console.mobile.ui.components.common.new.ActionButton
import com.console.mobile.ui.components.common.new.ActionButtonKind
import com.console.mobile.ui.components.common.new.Banner
import com.console.mobile.ui.components.common.new.BaseSheet
import com.console.mobile.ui.components.common.new.Note
import com.console.mobile.ui.components.common.new.Section
import com.console.mobile.ui.components.common.new.SectionDivider
import com.console.mobile.ui.components.common.new.TabPill
import com.console.mobile.ui.components.common.new.TextInput
import com.console.mobile.ui.components.confirmAlert
import com.console.mobile.ui.theme.NewTheme
import console.v1.SttAccountStatus
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.Check
import io.github.lyxnx.compose.ui.tablericons.outline.Login
import io.github.lyxnx.compose.ui.tablericons.outline.Refresh
import kotlinx.coroutines.launch

private const val STT_CLOUDFLARE = "cloudflare"
private const val STT_GROQ = "groq"
private const val STT_OPENAI = "openai"
private const val STT_TINYASR = "tinyasr"

private fun tinyAsrDownloadText(stt: console.v1.SttStatus?): String =
    when (stt?.tinyasr_state) {
        "downloading" -> "Downloading model \u2026 ${stt.tinyasr_percent ?: 0}%"
        "error" -> "Model download failed \u2014 install from Integrations"
        "ready" -> "Ready \u2014 on this server"
        else -> "Free \u2014 no API key, on this server"
    }

private fun sttProviderLabel(provider: String): String =
    when (provider) {
        STT_CLOUDFLARE -> "Cloudflare"
        STT_GROQ -> "Groq"
        STT_OPENAI -> "OpenAI"
        STT_TINYASR -> "TinyASR"
        else -> provider.ifBlank { "Speech-to-text" }
    }

/**
 * Speech-to-text accounts under the AI providers. Each provider's key is
 * pasted once, stored on the server and never read back; the status row only
 * reports which accounts exist and which one is active. Dictation is a server
 * capability rather than a chat provider, so it has its own status and a
 * direct credential sheet instead of an OAuth browser trip.
 */
@Composable
fun SttAccountSection(serverId: String?) {
    val authState by AppContainer.authStateHolder.slices.collectFor(serverId)
    val stt = authState.sttStatus
    val configured = stt?.configured == true
    val accounts = stt?.accounts.orEmpty()
    val active = accounts.firstOrNull { it.active }
    val fromEnv = (active?.source ?: stt?.source) == "env"
    var sheetOpen by remember { mutableStateOf(false) }

    Section("Speech to Text") {
        Row(
            modifier = Modifier.fillMaxWidth().padding(horizontal = 18.dp, vertical = 14.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Column(modifier = Modifier.weight(1f).padding(end = 12.dp)) {
                Text("Speech to Text", color = NewTheme.TextPrimary, fontSize = 17.sp, maxLines = 1)
                Text(
                    when {
                        !configured -> "Not connected"
                        fromEnv -> "Connected — managed by the server"
                        active != null -> "Using ${sttProviderLabel(active.provider)}"
                        else -> "Connected"
                    },
                    color = if (configured) NewTheme.Success else NewTheme.TextMuted,
                    fontSize = 13.sp,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.padding(top = 1.dp),
                )
                if (configured) {
                    Text(
                        "Transcribes recordings with ${stt?.model?.takeIf { it.isNotBlank() } ?: "Whisper"}.",
                        color = NewTheme.TextMuted,
                        fontSize = 12.sp,
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.padding(top = 2.dp),
                    )
                }
            }
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                // An environment-supplied account is not ours to remove: a
                // disconnect button would appear to work and change nothing.
                if (configured && !fromEnv) {
                    ActionButton(
                        text = "Disconnect",
                        onClick = {
                            confirmAlert(
                                "Disconnect Speech to Text",
                                "Stored accounts will be removed. Accounts supplied by the server environment stay configured.",
                                listOf(
                                    ConfirmButton("Cancel", cancel = true),
                                    ConfirmButton("Disconnect", destructive = true, onPress = {
                                        AppContainer.actionScope.launch {
                                            try {
                                                AppContainer.authRepository.clearSttConfig(serverId ?: return@launch)
                                            } catch (e: Exception) {
                                                confirmAlert("Disconnect Failed", e.message ?: "Couldn't disconnect.")
                                            }
                                        }
                                    }),
                                ),
                            )
                        },
                        enabled = !authState.sttBusy,
                        loading = authState.sttBusy,
                        kind = ActionButtonKind.Danger,
                        surface = NewTheme.Raised,
                        compact = true,
                    )
                }
                ActionButton(
                    text = if (configured) "Replace" else "Connect",
                    onClick = { sheetOpen = true },
                    enabled = !authState.sttBusy && !fromEnv,
                    icon = if (configured) TablerIcons.Outline.Refresh else TablerIcons.Outline.Login,
                    kind = if (configured) ActionButtonKind.Secondary else ActionButtonKind.Primary,
                    surface = NewTheme.Raised,
                    compact = true,
                )
            }
        }
        accounts.forEach { account ->
            SectionDivider()
            SttAccountRow(account, serverId, busy = authState.sttBusy, stt = stt)
        }
    }
    Note(
        "Cloudflare uses an account ID and API token; Groq and OpenAI use an API key; TinyASR is free with no key (its model installs from the server's Integrations settings). Everything stays on the server and dictation uses the active account.",
    )

    if (sheetOpen) {
        SttConfigSheet(
            serverId,
            initialProvider =
                when (active?.provider) {
                    STT_GROQ -> STT_GROQ
                    STT_OPENAI -> STT_OPENAI
                    STT_TINYASR -> STT_TINYASR
                    else -> STT_CLOUDFLARE
                },
            onDismiss = { sheetOpen = false },
        )
    }
}

/** One stored (or environment-supplied) account, with an explicit switch action. */
@Composable
private fun SttAccountRow(
    account: SttAccountStatus,
    serverId: String?,
    busy: Boolean,
    stt: console.v1.SttStatus? = null,
) {
    Row(
        modifier = Modifier.fillMaxWidth().padding(horizontal = 18.dp, vertical = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(modifier = Modifier.weight(1f).padding(end = 12.dp)) {
            Text(sttProviderLabel(account.provider), color = NewTheme.TextPrimary, fontSize = 15.sp, maxLines = 1)
            Text(
                when {
                    account.source == "env" -> "From server environment"
                    account.provider == STT_TINYASR -> tinyAsrDownloadText(stt)
                    account.provider == STT_CLOUDFLARE && !account.account_id.isNullOrBlank() -> "Account ${account.account_id}"
                    else -> "Key stored on the server"
                },
                color = NewTheme.TextMuted,
                fontSize = 12.sp,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.padding(top = 1.dp),
            )
        }
        if (account.active) {
            Icon(
                TablerIcons.Outline.Check,
                contentDescription = "Active",
                tint = NewTheme.Success,
                modifier = Modifier.size(18.dp),
            )
        } else if (account.source != "env") {
            ActionButton(
                text = "Use",
                onClick = {
                    AppContainer.actionScope.launch {
                        try {
                            AppContainer.authRepository.setActiveSttProvider(serverId ?: return@launch, account.provider)
                        } catch (e: Exception) {
                            confirmAlert("Switch Failed", e.message ?: "Couldn't switch the active account.")
                        }
                    }
                },
                enabled = !busy,
                loading = busy,
                kind = ActionButtonKind.Secondary,
                surface = NewTheme.Raised,
                compact = true,
            )
        }
    }
}

/**
 * Paste sheet for one provider. Switching providers drops whatever was typed
 * for the other one; a successful save drops every secret before closing, the
 * same way the GitHub and API-key sheets do.
 */
@Composable
private fun SttConfigSheet(
    serverId: String?,
    initialProvider: String,
    onDismiss: () -> Unit,
) {
    var provider by remember { mutableStateOf(initialProvider) }
    var accountId by remember { mutableStateOf("") }
    var apiToken by remember { mutableStateOf("") }
    var apiKey by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    val scope = rememberCoroutineScope()

    fun selectProvider(next: String) {
        provider = next
        accountId = ""
        apiToken = ""
        apiKey = ""
        error = null
    }

    BaseSheet(onDismiss = { if (!busy) onDismiss() }, title = "Connect Speech to Text") {
        Note("Choose a provider. Credentials are stored on this server only and are never shown again — save again to replace one.")
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            TabPill(
                "Cloudflare",
                selected = provider == STT_CLOUDFLARE,
                onClick = { selectProvider(STT_CLOUDFLARE) },
            )
            TabPill(
                "Groq",
                selected = provider == STT_GROQ,
                onClick = { selectProvider(STT_GROQ) },
            )
            TabPill(
                "OpenAI",
                selected = provider == STT_OPENAI,
                onClick = { selectProvider(STT_OPENAI) },
            )
            TabPill(
                "TinyASR",
                selected = provider == STT_TINYASR,
                onClick = { selectProvider(STT_TINYASR) },
            )
        }
        if (provider == STT_CLOUDFLARE) {
            TextInput(
                label = "Cloudflare account ID",
                value = accountId,
                onValueChange = {
                    accountId = it
                    error = null
                },
                placeholder = "e.g. e32ab932dec1b35e0df9c0ec56ab6c8f",
                monospace = true,
            )
            TextInput(
                label = "API token",
                value = apiToken,
                onValueChange = {
                    apiToken = it
                    error = null
                },
                placeholder = "Workers AI API token",
                monospace = true,
                secret = true,
            )
        } else if (provider == STT_TINYASR) {
            Note("Free on this server \u2014 no API key. The English model downloads to the server from its Integrations settings; while it downloads the mic stays muted \u2014 there is no cloud fallback.")
        } else {
            TextInput(
                label = if (provider == STT_OPENAI) "OpenAI API key" else "Groq API key",
                value = apiKey,
                onValueChange = {
                    apiKey = it
                    error = null
                },
                placeholder = if (provider == STT_OPENAI) "sk-…" else "gsk_…",
                monospace = true,
                secret = true,
            )
        }
        error?.let { Banner(it, modifier = Modifier.padding(top = 12.dp)) }
        ActionButton(
            text = "Connect",
            onClick = {
                val selectedProvider = provider
                val selectedAccountId = accountId.trim()
                val selectedToken = apiToken.trim()
                val selectedKey = apiKey.trim()
                busy = true
                error = null
                scope.launch {
                    try {
                        AppContainer.authRepository.setSttConfig(
                            serverId ?: return@launch,
                            selectedProvider,
                            if (selectedProvider == STT_CLOUDFLARE) selectedAccountId else null,
                            if (selectedProvider == STT_CLOUDFLARE) selectedToken else if (selectedProvider == STT_TINYASR) "" else selectedKey,
                        )
                        // Done with the credentials: drop them before closing.
                        accountId = ""
                        apiToken = ""
                        apiKey = ""
                        onDismiss()
                    } catch (e: Exception) {
                        error = e.message ?: "Couldn't save the credentials."
                    } finally {
                        busy = false
                    }
                }
            },
            enabled = (provider == STT_TINYASR || if (provider == STT_CLOUDFLARE) accountId.isNotBlank() && apiToken.isNotBlank() else apiKey.isNotBlank()) && !busy,
            loading = busy,
            kind = ActionButtonKind.Primary,
            modifier = Modifier.fillMaxWidth().padding(top = 16.dp),
        )
    }
}

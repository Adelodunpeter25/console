package com.console.mobile.feature.settings

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.console.mobile.AppContainer
import com.console.mobile.data.account.AccountServer
import com.console.mobile.data.api.ConsoleApi
import com.console.mobile.data.api.EgressStatus
import com.console.mobile.ui.components.common.new.ActionButton
import com.console.mobile.ui.components.common.new.BaseSheet
import com.console.mobile.ui.components.common.new.Section
import com.console.mobile.ui.components.common.new.SectionCard
import com.console.mobile.ui.components.common.new.SectionDivider
import com.console.mobile.ui.theme.NewTheme
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** The last settings read from each server, shown while they are read again. */
private val lastStatus = mutableMapOf<String, EgressStatus>()

/** A server's internet sharing and the route its agent browser takes. */
@Composable
fun ServerInternet(
    server: AccountServer,
    online: Boolean?,
) {
    val scope = rememberCoroutineScope()
    var status by remember(server.id) { mutableStateOf(lastStatus[server.id]) }
    // Counts requests, so a late quiet read cannot undo a newer change.
    var revision by remember(server.id) { mutableIntStateOf(0) }
    var busy by remember(server.id) { mutableStateOf(false) }
    var error by remember(server.id) { mutableStateOf<String?>(null) }
    var test by remember(server.id) { mutableStateOf<String?>(null) }
    var choosing by remember(server.id) { mutableStateOf(false) }

    fun call(block: suspend (ConsoleApi) -> Unit) {
        val api = AppContainer.accountSync.connectionId(server)?.let(AppContainer.settingsServers::api) ?: return
        revision++
        busy = true
        error = null
        scope.launch {
            try {
                block(api)
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                test = null
                error = e.message ?: "Could not reach the server."
            } finally {
                busy = false
            }
        }
    }

    // Asked without waiting for the online check, which takes a request of its own.
    val reachable = online != false
    LaunchedEffect(server.id, reachable) {
        if (!reachable) return@LaunchedEffect
        val api = AppContainer.accountSync.connectionId(server)?.let(AppContainer.settingsServers::api) ?: return@LaunchedEffect
        call { status = it.egressStatus() }
        val asked = revision
        // The server answers from its last check-in while it fetches a newer one.
        delay(3_000)
        val fresh = runCatching { api.egressStatus() }.getOrNull()
        if (fresh != null && revision == asked) status = fresh
    }
    LaunchedEffect(server.id, status) {
        status?.let { lastStatus[server.id] = it }
    }

    Section("Internet") {
        SectionCard {
            val current = status
            if (online == false || current == null) {
                Text(
                    when {
                        online == false -> "Bring ${server.name} online to change these."
                        error != null -> "These settings could not be loaded."
                        else -> "Loading…"
                    },
                    color = NewTheme.TextSecondary,
                    fontSize = 14.sp,
                    modifier = Modifier.fillMaxWidth().padding(horizontal = 18.dp, vertical = 14.dp),
                )
                return@SectionCard
            }
            ServerSettingRow("Share internet", "Let your other servers browse through ${server.name}") {
                Switch(
                    checked = current.share,
                    onCheckedChange = { on ->
                        test = null
                        call { status = it.updateEgress(share = on) }
                    },
                    enabled = !busy,
                )
            }
            SectionDivider()
            ServerSettingRow("Agent browses through", "The browser the agent uses on ${server.name}") {
                val chosen = current.peers.firstOrNull { it.id == current.via }
                ActionButton(
                    chosen?.name ?: if (current.via.isEmpty()) "Direct" else "Removed server",
                    { choosing = true },
                    surface = NewTheme.Raised,
                    enabled = !busy,
                )
            }
            val fallback = current.fallback
            if (fallback != null && current.via.isNotEmpty()) {
                val name = current.peers.firstOrNull { it.id == current.via }?.name ?: "that server"
                SectionDivider()
                ServerSettingRow(
                    "Use direct when $name is offline",
                    if (current.offline) {
                        "$name is offline, so ${server.name} is going direct for now"
                    } else {
                        "Sites may block you while it is direct"
                    },
                ) {
                    Switch(
                        checked = fallback,
                        onCheckedChange = { on ->
                            test = null
                            call { status = it.updateEgress(fallback = on) }
                        },
                        enabled = !busy,
                    )
                }
            }
            SectionDivider()
            ServerSettingRow("Check the connection", test ?: "See which address websites see") {
                ActionButton(
                    "Test",
                    {
                        test = "Testing…"
                        call { test = "Websites see ${it.testEgress()}" }
                    },
                    surface = NewTheme.Raised,
                    enabled = !busy,
                )
            }
        }
    }
    error?.takeIf { online != false }?.let { Text(it, color = NewTheme.Danger, fontSize = 13.sp, modifier = Modifier.padding(top = 8.dp, start = 4.dp)) }

    val current = status
    if (choosing && current != null) {
        BaseSheet(onDismiss = { choosing = false }, title = "Agent browses through") {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                fun choose(id: String) {
                    choosing = false
                    test = null
                    call { status = it.updateEgress(via = id) }
                }
                ActionButton("Direct", { choose("") }, modifier = Modifier.fillMaxWidth())
                current.peers.forEach { peer ->
                    ActionButton(
                        if (peer.share) peer.name else "${peer.name} (not sharing)",
                        { choose(peer.id) },
                        enabled = peer.share,
                        modifier = Modifier.fillMaxWidth(),
                    )
                }
            }
        }
    }
}

@Composable
internal fun ServerSettingRow(
    title: String,
    line: String,
    warning: String? = null,
    control: @Composable () -> Unit,
) {
    Row(
        Modifier.fillMaxWidth().padding(horizontal = 18.dp, vertical = 14.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Column(Modifier.weight(1f)) {
            Text(title, color = NewTheme.TextPrimary, fontSize = 14.sp)
            Text(line, color = NewTheme.TextSecondary, fontSize = 12.sp, modifier = Modifier.padding(top = 2.dp))
            warning?.let { Text(it, color = NewTheme.Warning, fontSize = 12.sp, modifier = Modifier.padding(top = 2.dp)) }
        }
        control()
    }
}

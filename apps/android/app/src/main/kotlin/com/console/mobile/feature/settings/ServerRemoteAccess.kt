package com.console.mobile.feature.settings

import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.console.mobile.AppContainer
import com.console.mobile.data.account.AccountServer
import com.console.mobile.data.api.RemoteAccessStatus
import com.console.mobile.ui.components.common.new.Section
import com.console.mobile.ui.components.common.new.SectionCard
import com.console.mobile.ui.theme.NewTheme
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

/** One server's setting as last read. Outlives the page, so a change still running when it closes is not lost. */
private class RemoteAccess {
    /** The server has answered with this setting. One with the feature off never does, and shows nothing. */
    var known by mutableStateOf(false)

    /** Null when the last request left it unclear. */
    var status by mutableStateOf<RemoteAccessStatus?>(null)
    var busy by mutableStateOf(false)
    var error by mutableStateOf<String?>(null)

    /** The running request is a change, which a new read must not overtake. */
    private var changing = false

    /** Counts requests, so a late reply cannot undo a newer one. */
    private var revision = 0

    /** Reads the setting, or changes it to [change]. */
    fun request(
        server: AccountServer,
        change: Boolean? = null,
    ) {
        if (changing) return
        val api = AppContainer.accountSync.connectionId(server)?.let(AppContainer.settingsServers::api) ?: return
        val asked = ++revision
        busy = true
        changing = change != null
        error = null
        AppContainer.actionScope.launch {
            var failed: String? = null

            suspend fun attempt(send: suspend () -> RemoteAccessStatus?): Result<RemoteAccessStatus?> =
                try {
                    Result.success(send())
                } catch (e: CancellationException) {
                    throw e
                } catch (e: Exception) {
                    if (failed == null) failed = e.message ?: "Could not reach the server."
                    Result.failure(e)
                }

            var answer = attempt { if (change == null) api.remoteAccess() else api.setRemoteAccess(change) }
            // A failed change may have been saved even so: ask.
            if (change != null && answer.isFailure) answer = attempt { api.remoteAccess() }
            if (asked != revision) return@launch
            status = answer.getOrNull()
            if (answer.isSuccess) known = status != null
            // Saved after all, so there is nothing to report.
            error = failed.takeUnless { change != null && status?.allow == change }
            busy = false
            changing = false
        }
    }
}

private val accessByServer = mutableMapOf<String, RemoteAccess>()

/** Lets the account's other servers work on this one. */
@Composable
fun ServerRemoteAccess(
    server: AccountServer,
    online: Boolean?,
) {
    val access = accessByServer.getOrPut(server.id) { RemoteAccess() }
    val reachable = online != false
    LaunchedEffect(server.id, reachable) {
        if (reachable) access.request(server)
    }
    if (!access.known) return

    Section("Remote access") {
        SectionCard {
            val current = access.status
            if (!reachable || current == null) {
                Text(
                    when {
                        !reachable -> "Bring ${server.name} online to change this."
                        access.busy -> "Loading…"
                        else -> "This setting could not be loaded."
                    },
                    color = NewTheme.TextSecondary,
                    fontSize = 14.sp,
                    modifier = Modifier.fillMaxWidth().padding(horizontal = 18.dp, vertical = 14.dp),
                )
                return@SectionCard
            }
            ServerSettingRow(
                "Let my other servers work here",
                "They can run commands and use the logins saved on this server.",
                warning =
                    if (current.protected) {
                        null
                    } else {
                        "This server can't hide its login files, so those commands can read and copy them."
                    },
            ) {
                Switch(
                    checked = current.allow,
                    onCheckedChange = { access.request(server, change = it) },
                    enabled = !access.busy,
                )
            }
        }
    }
    access.error?.takeIf { reachable }?.let {
        Text(it, color = NewTheme.Danger, fontSize = 13.sp, modifier = Modifier.padding(top = 8.dp, start = 4.dp))
    }
}

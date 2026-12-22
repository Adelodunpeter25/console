package com.console.mobile.data.repo

import com.console.mobile.data.store.IntegrationsStateHolder
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** The server-side binaries (git, gh, ...) Console can install, per server. */
class IntegrationsRepository(
    private val servers: SettingsServers,
    private val integrationsState: IntegrationsStateHolder,
    private val scope: CoroutineScope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate),
) {
    fun loadIntegrations(serverId: String) {
        val api = servers.api(serverId) ?: return
        scope.launch {
            integrationsState.patch(serverId) { it.copy(loading = true, error = null) }
            try {
                val response = withContext(Dispatchers.IO) { api.getIntegrations() }
                integrationsState.patch(serverId) { it.copy(integrations = response.integrations, loading = false, loaded = true, error = null) }
            } catch (e: Exception) {
                if (e is kotlinx.coroutines.CancellationException) throw e
                // Keep the last known rows. Clearing them on a transient
                // failure would flash every installed binary as missing.
                integrationsState.patch(serverId) { it.copy(loading = false, loaded = true, error = e.message ?: "Failed to load integrations") }
            }
        }
    }

    /**
     * Install one integration the official way for the server's platform.
     * Shares the refresh busy/error flags: one in-flight operation at a time,
     * and a failed install reads like a failed refresh. Success replaces the
     * rows, so the button flips to Installed with no extra fetch.
     */
    fun installIntegration(
        serverId: String,
        id: String,
    ) {
        val api = servers.api(serverId) ?: return
        scope.launch {
            integrationsState.patch(serverId) { it.copy(loading = true, error = null) }
            try {
                val response = withContext(Dispatchers.IO) { api.installIntegration(id) }
                integrationsState.patch(serverId) { it.copy(integrations = response.integrations, loading = false, error = null) }
            } catch (e: Exception) {
                if (e is kotlinx.coroutines.CancellationException) throw e
                integrationsState.patch(serverId) { it.copy(loading = false, error = e.message ?: "Failed to install integration") }
            }
        }
    }

    /**
     * Update one outdated integration to its latest release the official
     * way for the server's platform. Same busy/error contract as install:
     * success replaces the rows so the Update button disappears.
     */
    fun updateIntegration(
        serverId: String,
        id: String,
    ) {
        val api = servers.api(serverId) ?: return
        scope.launch {
            integrationsState.patch(serverId) { it.copy(loading = true, error = null) }
            try {
                val response = withContext(Dispatchers.IO) { api.updateIntegration(id) }
                integrationsState.patch(serverId) { it.copy(integrations = response.integrations, loading = false, error = null) }
            } catch (e: Exception) {
                if (e is kotlinx.coroutines.CancellationException) throw e
                integrationsState.patch(serverId) { it.copy(loading = false, error = e.message ?: "Failed to update integration") }
            }
        }
    }
}

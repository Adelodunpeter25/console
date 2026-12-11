package com.console.mobile.data.repo

import com.console.mobile.data.store.UsageStateHolder
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** Provider usage, per server: a chat reads its own server's, Settings the picked one's. */
class UsageRepository(
    private val servers: SettingsServers,
    private val usageState: UsageStateHolder,
    private val scope: CoroutineScope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate),
) {
    companion object {
        const val STALE_MS = 30_000L
    }

    fun loadAllUsage(
        serverId: String,
        force: Boolean = false,
    ) {
        val api = servers.api(serverId) ?: return
        val current = usageState.stateOf(serverId)
        val last = current.lastFetchedAt
        val isStale = last == null || (System.currentTimeMillis() - last) > STALE_MS
        if (!force && !isStale && current.reports.isNotEmpty()) return

        scope.launch {
            usageState.patch(serverId) { it.copy(loading = true, error = null) }
            try {
                val reports = withContext(Dispatchers.IO) { api.getAllUsage() }
                usageState.patch(serverId) {
                    it.copy(
                        reports = reports,
                        loading = false,
                        error = null,
                        lastFetchedAt = System.currentTimeMillis(),
                    )
                }
            } catch (e: Exception) {
                if (e is kotlinx.coroutines.CancellationException) throw e
                usageState.patch(serverId) { it.copy(loading = false, error = e.message ?: "Failed to load usage") }
            }
        }
    }

    fun loadStats(
        serverId: String,
        days: Int,
    ) {
        val api = servers.api(serverId) ?: return
        scope.launch {
            usageState.patch(serverId) { it.copy(statsLoading = true, statsDays = days, statsError = null) }
            try {
                val stats = withContext(Dispatchers.IO) { api.getUsageStats(days) }
                // A newer range pick may have landed while this was in flight.
                usageState.patch(serverId) {
                    if (it.statsDays != days) it else it.copy(stats = stats, statsLoading = false)
                }
            } catch (e: Exception) {
                if (e is kotlinx.coroutines.CancellationException) throw e
                usageState.patch(serverId) { it.copy(statsLoading = false, statsError = e.message ?: "Failed to load usage stats") }
            }
        }
    }

    fun loadUsage(
        serverId: String,
        providerId: String,
    ) {
        val api = servers.api(serverId) ?: return
        val current = usageState.stateOf(serverId)
        val cached = current.reports[providerId]
        val last = current.lastFetchedAt
        val isStale = last == null || (System.currentTimeMillis() - last) > STALE_MS
        if (cached != null && !isStale) return

        scope.launch {
            usageState.patch(serverId) {
                it.copy(loadingByProvider = it.loadingByProvider + (providerId to true))
            }
            try {
                val report = withContext(Dispatchers.IO) { api.getProviderUsage(providerId) }
                usageState.patch(serverId) {
                    it.copy(
                        reports = it.reports + (providerId to report),
                        loadingByProvider = it.loadingByProvider + (providerId to false),
                        lastFetchedAt = System.currentTimeMillis(),
                    )
                }
            } catch (e: Exception) {
                if (e is kotlinx.coroutines.CancellationException) throw e
                usageState.patch(serverId) {
                    it.copy(
                        loadingByProvider = it.loadingByProvider + (providerId to false),
                        error = e.message ?: "Failed to load usage for $providerId",
                    )
                }
            }
        }
    }

    fun invalidate(
        serverId: String,
        providerId: String? = null,
    ) {
        usageState.invalidate(serverId, providerId)
    }
}

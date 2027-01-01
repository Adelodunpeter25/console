package com.console.mobile.data.repo

import com.console.mobile.data.account.AccountServer
import com.console.mobile.data.store.EnvironmentsStateHolder
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * Keeps the saved connections in step with the servers on the signed-in
 * account: adds new ones, follows renames, and connects through whichever of a
 * server's addresses answers.
 */
class AccountSync(
    private val accounts: AccountRepository,
    private val environments: EnvironmentsRepository,
    private val state: EnvironmentsStateHolder,
    private val onSynced: () -> Unit = {},
    private val prefs: android.content.SharedPreferences? = null,
    /** Whether the saved connection with this id is answering right now. */
    private val isOnline: suspend (String) -> Boolean = { false },
) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    /** Saves every account server as a connection. Returns how many the account has. */
    /** [known] skips the fetch when the caller already has the list. */
    suspend fun sync(known: List<AccountServer>? = null): Int {
        val servers = known ?: accounts.refreshServers()
        withContext(Dispatchers.IO) {
            for (s in servers) {
                val url = s.baseUrl.ifBlank { continue }
                val saved = savedFor(s)
                if (saved == null) {
                    environments.connectUrl(s.name, url)
                } else if (saved.name != s.name) {
                    // The account owns the name, so a rename on another device shows up here.
                    environments.updateEnvironment(saved.id, name = s.name)
                }
            }
        }
        // Checked after the list is saved so a slow server never holds up sign-in.
        for (s in servers) scope.launch { useReachableAddress(s) }
        prefs?.edit()?.putLong(KEY_SYNCED_AT, System.currentTimeMillis())?.apply()
        onSynced()
        return servers.size
    }

    /**
     * Whether a launch has to fetch the full server list: a server the phone
     * has no connection for yet, or names not refreshed in a while.
     */
    fun needsFullSync(): Boolean {
        val syncedAt = prefs?.getLong(KEY_SYNCED_AT, 0L) ?: 0L
        if (System.currentTimeMillis() - syncedAt !in 0..FULL_SYNC_EVERY_MS) return true
        val saved = state.state.value.environments.map { it.url.trimEnd('/').lowercase() }
        return accounts.startupServers.value.any { s -> s.addresses.none { it.trimEnd('/').lowercase() in saved } }
    }

    /** Renames a server for every device on the account. */
    suspend fun rename(
        id: String,
        name: String,
    ) {
        accounts.renameServer(id, name)
        val saved =
            accounts.servers.value
                .firstOrNull { it.id == id }
                ?.let { savedFor(it) }
        if (saved != null) environments.updateEnvironment(saved.id, name = name)
    }

    /** The id of the saved connection for [s], if it has one. */
    fun connectionId(s: AccountServer): String? = savedFor(s)?.id

    /** Signs out and forgets the servers that came with the account. */
    suspend fun signOut() {
        accounts.signOut()
        withContext(Dispatchers.IO) {
            for (env in state.state.value.environments
                .toList()) {
                environments.removeEnvironment(env.id)
            }
        }
    }

    /** The saved connection for [s], whichever of its addresses it was saved under. */
    private fun savedFor(s: AccountServer) =
        state.state.value.environments.firstOrNull { e ->
            s.addresses.any { it.trimEnd('/').equals(e.url.trimEnd('/'), ignoreCase = true) }
        }

    /** Points the saved connection at the address that answers, keeping the current one while it does. */
    private suspend fun useReachableAddress(s: AccountServer) {
        val saved = savedFor(s) ?: return
        // One address leaves nothing to choose, and one that answers is kept anyway.
        if (s.addresses.size < 2 || isOnline(saved.id)) return
        val current = saved.url.trimEnd('/')
        val ordered = listOf(current) + s.addresses.filter { it.trimEnd('/') != current }
        val address = accounts.reachableAddress(ordered) ?: return
        if (address.trimEnd('/') != current) environments.updateEnvironment(saved.id, url = address, sameServer = true)
    }

    private companion object {
        const val KEY_SYNCED_AT = "account_synced_at"
        const val FULL_SYNC_EVERY_MS = 6 * 60 * 60 * 1000L
    }
}

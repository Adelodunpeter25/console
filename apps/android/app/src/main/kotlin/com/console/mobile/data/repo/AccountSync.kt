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
        onSynced()
        return servers.size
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
        val current = saved.url.trimEnd('/')
        val ordered = listOf(current) + s.addresses.filter { it.trimEnd('/') != current }
        val address = accounts.reachableAddress(ordered) ?: return
        if (address.trimEnd('/') != current) environments.updateEnvironment(saved.id, url = address, sameServer = true)
    }
}

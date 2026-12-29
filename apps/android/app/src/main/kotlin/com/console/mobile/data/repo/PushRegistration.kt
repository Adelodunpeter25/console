package com.console.mobile.data.repo

import com.console.mobile.core.notification.PushCrypto
import com.console.mobile.data.local.AccountStore
import com.console.mobile.data.store.EnvironmentsStateHolder
import com.google.firebase.messaging.FirebaseMessaging
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch

/**
 * Tells the account where to reach this phone, and each server which key to
 * seal notifications with. Safe to repeat, so it runs on every account sync.
 */
class PushRegistration(
    private val accounts: AccountRepository,
    private val store: AccountStore,
    private val settingsServers: SettingsServers,
    private val environments: EnvironmentsStateHolder,
) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    fun register() {
        if (accounts.session.value == null) return
        FirebaseMessaging.getInstance().token.addOnSuccessListener { token ->
            scope.launch {
                attempt { accounts.setPushToken(token) }
                val deviceId = store.deviceId().ifEmpty { return@launch }
                val publicKey = store.pushKeyPair(PushCrypto::newKeyPair).second
                for (server in accounts.startupServers.value) {
                    val id = connectionFor(server.id) ?: continue
                    launch { attempt { settingsServers.api(id)?.registerPush(deviceId, publicKey) } }
                }
            }
        }
    }

    fun privateKey(): String? = store.pushPrivateKey()

    /** The saved connection for an account server. */
    fun connectionFor(serverId: String): String? {
        val server = accounts.startupServers.value.firstOrNull { it.id == serverId } ?: return null
        return environments.state.value.environments
            .firstOrNull { e -> server.addresses.any { it.trimEnd('/').equals(e.url.trimEnd('/'), ignoreCase = true) } }
            ?.id
    }

    // An offline or older server just gets registered on a later sync.
    private suspend fun attempt(block: suspend () -> Unit) {
        try {
            block()
        } catch (e: CancellationException) {
            throw e
        } catch (_: Exception) {
        }
    }
}

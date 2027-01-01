package com.console.mobile.data.repo

import com.console.mobile.core.notification.PushCrypto
import com.console.mobile.data.local.AccountStore
import com.console.mobile.data.store.EnvironmentsStateHolder
import com.google.firebase.messaging.FirebaseMessaging
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.launch

/**
 * Tells the account where to reach this phone, and each server which key to
 * seal notifications with. Runs on every account sync, but only sends what
 * changed since the last registration that went through.
 */
class PushRegistration(
    private val accounts: AccountRepository,
    private val store: AccountStore,
    private val settingsServers: SettingsServers,
    private val environments: EnvironmentsStateHolder,
    private val prefs: android.content.SharedPreferences? = null,
) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    fun register() {
        if (accounts.session.value == null) return
        FirebaseMessaging.getInstance().token.addOnSuccessListener { token ->
            scope.launch {
                val deviceId = store.deviceId()
                val publicKey = store.pushKeyPair(PushCrypto::newKeyPair).second
                // A new token, key or sign-in invalidates every earlier registration.
                val identity = listOf(token, deviceId, publicKey, accounts.accountDeviceId().orEmpty()).joinToString("|").hashCode().toString()
                val fresh = System.currentTimeMillis() - (prefs?.getLong(KEY_AT, 0L) ?: 0L) in 0..REFRESH_EVERY_MS
                val same = fresh && prefs?.getString(KEY_IDENTITY, null) == identity
                val done = if (same) prefs?.getStringSet(KEY_SERVERS, null).orEmpty().toMutableSet() else mutableSetOf()
                if (!same) {
                    prefs?.edit()?.putString(KEY_IDENTITY, identity)?.putLong(KEY_AT, System.currentTimeMillis())?.remove(KEY_SERVERS)?.remove(KEY_ACCOUNT)?.apply()
                }
                if (prefs?.getBoolean(KEY_ACCOUNT, false) != true && attempt { accounts.setPushToken(token) }) {
                    prefs?.edit()?.putBoolean(KEY_ACCOUNT, true)?.apply()
                }
                if (deviceId.isEmpty()) return@launch
                val sent =
                    accounts.startupServers.value
                        .filter { it.id !in done }
                        .mapNotNull { server ->
                            val id = connectionFor(server.id) ?: return@mapNotNull null
                            async { server.id.takeIf { attempt { settingsServers.api(id)?.registerPush(deviceId, publicKey) } } }
                        }.awaitAll()
                        .filterNotNull()
                if (sent.isNotEmpty()) prefs?.edit()?.putStringSet(KEY_SERVERS, done + sent)?.apply()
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
    private suspend fun attempt(block: suspend () -> Unit): Boolean =
        try {
            block()
            true
        } catch (e: CancellationException) {
            throw e
        } catch (_: Exception) {
            false
        }

    private companion object {
        const val KEY_IDENTITY = "push_identity"
        const val KEY_AT = "push_registered_at"
        const val KEY_ACCOUNT = "push_account_done"
        const val KEY_SERVERS = "push_servers_done"

        /** Registrations are repeated now and then in case a server lost one. */
        const val REFRESH_EVERY_MS = 7 * 24 * 60 * 60 * 1000L
    }
}

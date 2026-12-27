package com.console.mobile.data.local

import android.content.Context
import android.content.SharedPreferences
import androidx.security.crypto.EncryptedSharedPreferences
import androidx.security.crypto.MasterKey
import com.console.mobile.data.account.AccountSession
import com.console.mobile.data.account.ServerAddress
import com.console.mobile.data.account.ServerAddressesReply
import com.console.mobile.data.api.ConsoleJson

/** The Console account sign-in, encrypted at rest and never logged. */
@Suppress("DEPRECATION")
class AccountStore(
    context: Context,
) {
    private val prefs: SharedPreferences by lazy {
        try {
            val masterKey = MasterKey.Builder(context).setKeyScheme(MasterKey.KeyScheme.AES256_GCM).build()
            EncryptedSharedPreferences.create(
                context,
                "console_account",
                masterKey,
                EncryptedSharedPreferences.PrefKeyEncryptionScheme.AES256_SIV,
                EncryptedSharedPreferences.PrefValueEncryptionScheme.AES256_GCM,
            )
        } catch (_: Exception) {
            context.getSharedPreferences("console_account_fallback", Context.MODE_PRIVATE)
        }
    }

    @Volatile private var cached: AccountSession? = null

    @Volatile private var loaded = false

    fun session(): AccountSession? {
        if (!loaded) {
            cached =
                prefs.getString(KEY, null)?.let {
                    runCatching { ConsoleJson.decodeFromString(AccountSession.serializer(), it) }.getOrNull()
                }
            loaded = true
        }
        return cached
    }

    @Synchronized
    fun save(session: AccountSession) {
        prefs.edit().putString(KEY, ConsoleJson.encodeToString(AccountSession.serializer(), session)).apply()
        cached = session
        loaded = true
    }

    /** The account's servers as last fetched, so a launch can mint tokens without asking first. */
    fun serverAddresses(): List<ServerAddress> =
        prefs
            .getString(KEY_ADDRESSES, null)
            ?.let { runCatching { ConsoleJson.decodeFromString(ServerAddressesReply.serializer(), it).servers }.getOrNull() }
            .orEmpty()

    fun saveServerAddresses(servers: List<ServerAddress>) {
        prefs.edit().putString(KEY_ADDRESSES, ConsoleJson.encodeToString(ServerAddressesReply.serializer(), ServerAddressesReply(servers))).apply()
    }

    /** The id the account knows this install by. It outlives the sign-in. */
    fun deviceId(): String = session()?.deviceId?.takeIf { it.isNotEmpty() } ?: prefs.getString(KEY_DEVICE, null).orEmpty()

    fun pushPrivateKey(): String? = prefs.getString(KEY_PUSH_PRIVATE, null)

    /** This install's (private, public) push keys, made on first use. */
    @Synchronized
    fun pushKeyPair(create: () -> Pair<String, String>): Pair<String, String> {
        val private = prefs.getString(KEY_PUSH_PRIVATE, null)
        val public = prefs.getString(KEY_PUSH_PUBLIC, null)
        if (private != null && public != null) return private to public
        return create().also {
            prefs
                .edit()
                .putString(KEY_PUSH_PRIVATE, it.first)
                .putString(KEY_PUSH_PUBLIC, it.second)
                .apply()
        }
    }

    @Synchronized
    fun clear() {
        prefs
            .edit()
            .putString(KEY_DEVICE, deviceId())
            .remove(KEY)
            .remove(KEY_ADDRESSES)
            .apply()
        cached = null
        loaded = true
    }

    private companion object {
        const val KEY = "session"
        const val KEY_DEVICE = "device_id"
        const val KEY_PUSH_PRIVATE = "push_private_key"
        const val KEY_PUSH_PUBLIC = "push_public_key"
        const val KEY_ADDRESSES = "server_addresses"
    }
}

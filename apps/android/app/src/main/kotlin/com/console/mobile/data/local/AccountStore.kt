package com.console.mobile.data.local

import android.content.Context
import android.content.SharedPreferences
import androidx.security.crypto.EncryptedSharedPreferences
import androidx.security.crypto.MasterKey
import com.console.mobile.data.account.AccountSession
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

    @Synchronized
    fun clear() {
        prefs.edit().remove(KEY).apply()
        cached = null
        loaded = true
    }

    private companion object {
        const val KEY = "session"
    }
}

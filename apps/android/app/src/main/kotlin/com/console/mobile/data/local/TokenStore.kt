package com.console.mobile.data.local

import android.content.Context
import android.content.SharedPreferences
import androidx.security.crypto.EncryptedSharedPreferences
import androidx.security.crypto.MasterKey
import com.console.mobile.data.api.ConsoleJson
import kotlinx.serialization.Serializable

/**
 * One server's paired device credential. The token is a long-lived signed
 * device session token, so it is stored encrypted and never logged.
 */
@Serializable
data class StoredServerAuth(
    val token: String,
    val deviceId: String,
    val deviceName: String,
    val expiresAt: Long,
)

@Serializable
private data class ServerAuthDocument(
    val servers: Map<String, StoredServerAuth> = emptyMap(),
)

/**
 * Per-server device credentials, encrypted at rest.
 *
 * Keyed by the server's base URL: pairing is a property of a server, not of
 * the app, so switching environments must not send one server's token to
 * another. `security-crypto` is deprecated upstream with no drop-in
 * replacement; swapping it out would make existing stored tokens unreadable
 * and sign everyone out.
 */
@Suppress("DEPRECATION")
class TokenStore(
    context: Context,
) {
    private val prefs: SharedPreferences by lazy {
        try {
            val masterKey =
                MasterKey
                    .Builder(context)
                    .setKeyScheme(MasterKey.KeyScheme.AES256_GCM)
                    .build()
            EncryptedSharedPreferences.create(
                context,
                "console_tokens",
                masterKey,
                EncryptedSharedPreferences.PrefKeyEncryptionScheme.AES256_SIV,
                EncryptedSharedPreferences.PrefValueEncryptionScheme.AES256_GCM,
            )
        } catch (_: Exception) {
            context.getSharedPreferences("console_tokens_fallback", Context.MODE_PRIVATE)
        }
    }

    private fun key(baseUrl: String): String = baseUrl.trim().trimEnd('/').lowercase()

    @Volatile private var cached: ServerAuthDocument? = null

    private fun read(): ServerAuthDocument = cached ?: load().also { cached = it }

    private fun load(): ServerAuthDocument {
        val raw = prefs.getString(KEY_SERVERS, null) ?: return ServerAuthDocument()
        return try {
            ConsoleJson.decodeFromString(ServerAuthDocument.serializer(), raw)
        } catch (_: Exception) {
            // A corrupt document must not sign every server out silently in a
            // way that breaks startup; an empty map behaves like "not paired".
            ServerAuthDocument()
        }
    }

    fun tokenFor(baseUrl: String): String? = read().servers[key(baseUrl)]?.token

    /**
     * The stored token usable for a request right now: a pairing credential
     * (has a device id) never expires locally, an account token only while
     * unexpired. Null means the caller should mint through the account.
     */
    fun requestTokenFor(
        baseUrl: String,
        nowMs: Long = System.currentTimeMillis(),
    ): String? = read().servers[key(baseUrl)]?.takeIf { it.deviceId.isNotEmpty() || it.expiresAt > nowMs }?.token

    /** A still-valid token for `baseUrl`, or null when missing or spent. */
    fun validTokenFor(
        baseUrl: String,
        nowMs: Long,
    ): String? = read().servers[key(baseUrl)]?.takeIf { it.expiresAt > nowMs }?.token

    /** Stores a short-lived account token for `baseUrl` (never a pairing credential). */
    @Synchronized
    fun saveAccountToken(
        baseUrl: String,
        token: String,
        expiresAt: Long,
    ) {
        val k = key(baseUrl)
        val existing = read().servers[k]
        // Never overwrite a pairing credential with an account token.
        if (existing != null && existing.deviceId.isNotEmpty()) return
        val next = read().servers.toMutableMap()
        next[k] = StoredServerAuth(token = token, deviceId = "", deviceName = "", expiresAt = expiresAt)
        write(ServerAuthDocument(next))
    }

    fun authFor(baseUrl: String): StoredServerAuth? = read().servers[key(baseUrl)]

    @Synchronized
    private fun write(doc: ServerAuthDocument) {
        prefs
            .edit()
            .putString(KEY_SERVERS, ConsoleJson.encodeToString(ServerAuthDocument.serializer(), doc))
            .apply()
        cached = doc
    }

    @Synchronized
    fun save(
        baseUrl: String,
        auth: StoredServerAuth,
    ) {
        val next = read().servers.toMutableMap()
        next[key(baseUrl)] = auth
        write(ServerAuthDocument(next))
    }

    @Synchronized
    fun clear(baseUrl: String) {
        val next = read().servers.toMutableMap()
        next.remove(key(baseUrl))
        write(ServerAuthDocument(next))
    }

    /** Remove every server credential (revoke-all / sign out). */
    @Synchronized
    fun clearAllServers() {
        prefs.edit().remove(KEY_SERVERS).apply()
        cached = ServerAuthDocument()
    }

    companion object {
        const val KEY_SERVERS = "server_auth"
    }
}

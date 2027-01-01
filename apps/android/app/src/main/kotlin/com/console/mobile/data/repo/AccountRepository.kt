package com.console.mobile.data.repo

import com.console.mobile.core.util.resolveReachableUrl
import com.console.mobile.data.account.AccountApi
import com.console.mobile.data.account.AccountDevice
import com.console.mobile.data.account.AccountException
import com.console.mobile.data.account.AccountProfile
import com.console.mobile.data.account.AccountServer
import com.console.mobile.data.account.AccountSession
import com.console.mobile.data.account.EnrollCode
import com.console.mobile.data.account.PendingEnrollment
import com.console.mobile.data.account.ServerAddress
import com.console.mobile.data.local.AccountStore
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.async
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import okhttp3.OkHttpClient
import okhttp3.Request
import java.util.concurrent.ConcurrentHashMap

private class CachedToken(
    val token: String,
    val expiresAt: Long,
    val mintedAt: Long,
)

/** Mint the next token this long before the current one ends, so no request meets an expired one. */
private const val TOKEN_REFRESH_EARLY_MS = 120_000L

/** A phone clock that runs ahead makes every token look spent; reuse a fresh one anyway. */
private const val TOKEN_MIN_REUSE_MS = 60_000L

/** What the Account page last learned, kept here so reopening it shows it at once. */
data class AccountOverview(
    val devices: List<AccountDevice> = emptyList(),
    val skills: com.console.mobile.data.account.AccountSkills = com.console.mobile.data.account.AccountSkills(),
    /** Null until the control plane has answered; an older one never does. */
    val prompts: com.console.mobile.data.account.AccountPrompts? = null,
    val pending: List<PendingEnrollment> = emptyList(),
    /** Server id to reachability; null while the first check runs. */
    val online: Map<String, Boolean?> = emptyMap(),
    val loadedAt: Long = 0L,
)

/**
 * The Console account on this device: sign-in, the server list, and the
 * short-lived tokens servers accept. Everything here talks to the control plane
 * directly, so none of it needs a server to be reachable first.
 */
class AccountRepository(
    private val api: AccountApi,
    private val store: AccountStore,
    private val probeClient: OkHttpClient,
    private val tokenStore: com.console.mobile.data.local.TokenStore? = null,
    /** The sign-in ended (here, or revoked elsewhere): drop what was kept on the phone under it. */
    private val onSignedOut: () -> Unit = {},
) {
    private val _session = MutableStateFlow(store.session())
    val session: StateFlow<AccountSession?> = _session

    private val _servers = MutableStateFlow<List<AccountServer>>(emptyList())
    val servers: StateFlow<List<AccountServer>> = _servers

    val overview = MutableStateFlow(AccountOverview())

    // Startup-only view: just ids and addresses, fetched by the minimal
    // endpoint so the first loads can mint tokens without the full list.
    // The last launch's answer stands in until this one's arrives.
    private val _startupServers = MutableStateFlow(if (store.session() != null) store.serverAddresses() else emptyList())
    val startupServers: StateFlow<List<ServerAddress>> = _startupServers

    private val tokens = ConcurrentHashMap<String, CachedToken>()

    /** One lock per server, so requests that all need a token share one mint. */
    private val mintLocks = ConcurrentHashMap<String, Any>()

    /** When each server's last mint failed, so requests queued behind it share that answer too. */
    private val mintFailedAt = ConcurrentHashMap<String, Long>()

    // Completed once the account's servers are known, so the first session
    // load can wait for them instead of racing ahead with no token. A fetch
    // that fails also completes it (with the still-empty list), so nothing
    // waits forever; the Account page can retry later.
    private val serversReady = CompletableDeferred<Unit>()

    init {
        // Not signed in, or the servers are remembered: nothing to wait for.
        if (_session.value == null || _startupServers.value.isNotEmpty()) serversReady.complete(Unit)
    }

    val profile: AccountProfile? get() = _session.value?.profile

    /**
     * Debug harness only: a stand-in account, so a test install opens straight
     * into the app. The caller must point the control plane somewhere
     * unreachable: a real one would reject the token and sign the device out.
     */
    fun useHarnessSession() {
        val s =
            AccountSession(
                token = "harness-account-token",
                expiresAt = System.currentTimeMillis() + 365L * 24 * 60 * 60 * 1000,
                profile = AccountProfile("harness-user", "harness@example.com", "Harness"),
            )
        store.save(s)
        _session.value = s
    }

    suspend fun signUp(
        email: String,
        password: String,
        displayName: String,
    ): AccountProfile =
        withContext(Dispatchers.IO) {
            api.signUp(email, password, displayName)
            signInBlocking(email, password).profile
        }

    suspend fun signIn(
        email: String,
        password: String,
    ): AccountProfile = withContext(Dispatchers.IO) { signInBlocking(email, password).profile }

    private fun signInBlocking(
        email: String,
        password: String,
    ): AccountSession {
        val s = api.signIn(email, password, deviceName(), "android", store.deviceId())
        store.save(s)
        // Known before anyone sees the sign-in, so what it sets off can mint tokens.
        runCatching { rememberServers(api.serverAddresses(s.token)) }
        _session.value = s
        return s
    }

    suspend fun signOut() =
        withContext(Dispatchers.IO) {
            val token = _session.value?.token
            if (token != null) runCatching { api.signOut(token) }
            clearLocal()
        }

    private fun clearLocal() {
        tokenStore?.clearAllServers()
        store.clear()
        tokens.clear()
        _session.value = null
        _servers.value = emptyList()
        overview.value = AccountOverview()
        _startupServers.value = emptyList()
        if (!serversReady.isCompleted) serversReady.complete(Unit)
        onSignedOut()
    }

    /** Runs [block] with the session token; a rejected session signs the device out. */
    private fun <T> withToken(block: (String) -> T): T {
        val token = _session.value?.token ?: throw AccountException("Sign in to continue.", "unauthorized", 401)
        try {
            return block(token)
        } catch (e: AccountException) {
            if (e.isUnauthorized) clearLocal()
            throw e
        }
    }

    suspend fun refreshServers(): List<AccountServer> =
        withContext(Dispatchers.IO) {
            withToken { api.servers(it) }.also(::applyServers)
        }

    /**
     * The Account page in one request. A control plane without the combined
     * route answers 404; then the separate lists are fetched side by side.
     */
    suspend fun loadOverview(): com.console.mobile.data.account.AccountOverviewReply =
        withContext(Dispatchers.IO) {
            val reply =
                try {
                    withToken { api.overview(it) }
                } catch (e: AccountException) {
                    if (e.status != 404) throw e
                    coroutineScope {
                        val servers = async { withToken { api.servers(it) } }
                        val devices = async { runCatching { withToken { api.devices(it) } }.getOrNull() }
                        val pending = async { runCatching { withToken { api.pendingEnrollments(it) } }.getOrNull() }
                        val skills = async { runCatching { withToken { api.skills(it) } }.getOrNull() }
                        val prompts = async { runCatching { withToken { api.prompts(it) } }.getOrNull() }
                        com.console.mobile.data.account.AccountOverviewReply(
                            servers = servers.await(),
                            devices = devices.await() ?: overview.value.devices,
                            enrollments = pending.await() ?: overview.value.pending,
                            skills = skills.await() ?: overview.value.skills,
                            prompts = prompts.await() ?: overview.value.prompts,
                        )
                    }
                }
            applyServers(reply.servers)
            reply
        }

    private fun applyServers(list: List<AccountServer>) {
        _servers.value = list
        rememberServers(list.map { ServerAddress(id = it.id, baseUrl = it.baseUrl, irohUrl = it.irohUrl, relayUrl = it.relayUrl) })
    }

    private fun rememberServers(servers: List<ServerAddress>) {
        _startupServers.value = servers
        store.saveServerAddresses(servers)
    }

    /**
     * The minimal startup fetch: id and addresses only. Completes the
     * first-load gate on success, failure, or sign-out, so nothing waits
     * forever; the Account page still loads the full list later.
     */
    suspend fun primeStartupServers() {
        if (_session.value == null) {
            if (!serversReady.isCompleted) serversReady.complete(Unit)
            return
        }
        try {
            val servers = withContext(Dispatchers.IO) { withToken { api.serverAddresses(it) } }
            withContext(Dispatchers.IO) { rememberServers(servers) }
        } catch (e: Exception) {
            if (e is kotlinx.coroutines.CancellationException) throw e
        } finally {
            if (!serversReady.isCompleted) serversReady.complete(Unit)
        }
    }

// The account server list has been fetched at least once (or the fetch
    // failed and left it empty). The first-load session fetch waits on this.
    suspend fun awaitServersReady(timeoutMs: Long = 15_000L) {
        withTimeoutOrNull(timeoutMs) { serversReady.await() }
    }

    /** The same gate as a [kotlinx.coroutines.Deferred], for callers that
     *  collect rather than suspend (the event bus at startup). */
    fun serversReadyDeferred(): CompletableDeferred<Unit> = serversReady

    suspend fun devices(): List<AccountDevice> = withContext(Dispatchers.IO) { withToken { api.devices(it) } }

    suspend fun revokeDevice(id: String) = withContext(Dispatchers.IO) { withToken { api.revokeDevice(it, id) } }

    suspend fun renameDevice(
        id: String,
        name: String,
    ) = withContext(Dispatchers.IO) { withToken { api.renameDevice(it, id, name) } }

    suspend fun skills() = withContext(Dispatchers.IO) { withToken { api.skills(it) } }

    suspend fun prompts() = withContext(Dispatchers.IO) { withToken { api.prompts(it) } }

    suspend fun deleteSkill(key: String) = withContext(Dispatchers.IO) { withToken { api.deleteSkill(it, key) } }

    suspend fun dismissSkillImport() = withContext(Dispatchers.IO) { withToken { api.dismissSkillImport(it) } }

    suspend fun setPushToken(pushToken: String) = withContext(Dispatchers.IO) { withToken { api.setPushToken(it, pushToken) } }

    suspend fun revokeOtherDevices() = withContext(Dispatchers.IO) { withToken { api.revokeOtherDevices(it) } }

    /** The name this install signs in as, e.g. "Pixel 8". */
    private fun deviceName(): String {
        val manufacturer =
            android.os.Build.MANUFACTURER
                .replaceFirstChar { it.uppercase() }
        val model =
            android.os.Build.MODEL
                .trim()
        return when {
            model.isBlank() -> "Android phone"
            manufacturer.isNotBlank() && model.startsWith(manufacturer, ignoreCase = true) -> model
            manufacturer.isNotBlank() -> "$manufacturer $model"
            else -> model
        }
    }

    suspend fun pendingEnrollments(): List<PendingEnrollment> = withContext(Dispatchers.IO) { withToken { api.pendingEnrollments(it) } }

    suspend fun resolveEnrollment(
        id: String,
        approve: Boolean,
        name: String = "",
    ) = withContext(Dispatchers.IO) { withToken { api.resolveEnrollment(it, id, approve, name) } }

    suspend fun createEnrollCode(): EnrollCode = withContext(Dispatchers.IO) { withToken { api.createEnrollCode(it) } }

    suspend fun renameServer(
        id: String,
        name: String,
    ) = withContext(Dispatchers.IO) { withToken { api.renameServer(it, id, name) } }

    suspend fun revokeServer(id: String) =
        withContext(Dispatchers.IO) {
            withToken { api.revokeServer(it, id) }
            tokens.remove(id)
            Unit
        }

    /** The account server whose address is [url], if any. */
    fun serverForUrl(url: String): AccountServer? {
        val key = url.trim().trimEnd('/').lowercase()
        return _servers.value.firstOrNull { s -> s.addresses.any { it.trimEnd('/').lowercase() == key } }
    }

    /** The startup view of the server at [url], once its addresses are known. */
    fun startupServerForUrl(url: String): ServerAddress? {
        val key = url.trim().trimEnd('/').lowercase()
        return _startupServers.value.firstOrNull { s -> s.addresses.any { it.trimEnd('/').lowercase() == key } }
    }

    /**
     * The token a request to [url] should carry: its pairing credential, else a
     * short-lived account token. Null when the app has neither. Can block on
     * the control plane, so call it off the main thread; on the main thread it
     * only answers with a token already in hand.
     */
    fun requestTokenFor(url: String): String? {
        val stored = tokenStore?.authFor(url)
        // A pairing credential has a device id and never expires locally.
        if (stored != null && stored.deviceId.isNotEmpty()) return stored.token
        val now = System.currentTimeMillis()
        if (stored != null && stored.expiresAt - now > TOKEN_REFRESH_EARLY_MS) return stored.token
        val usable = stored?.takeIf { it.expiresAt > now }?.token
        if (android.os.Looper.myLooper() == android.os.Looper.getMainLooper()) return usable
        return accountToken(url) ?: usable
    }

    private fun accountToken(url: String): String? {
        // The startup view is enough here: minting needs only the id. The
        // full list stays for the Account page.
        val id = serverForUrl(url)?.id ?: startupServerForUrl(url)?.id ?: return null
        val askedAt = android.os.SystemClock.elapsedRealtime()
        synchronized(mintLocks.getOrPut(id) { Any() }) {
            val now = System.currentTimeMillis()
            tokens[id]
                ?.takeIf { it.expiresAt - now > TOKEN_REFRESH_EARLY_MS || now - it.mintedAt in 0..TOKEN_MIN_REUSE_MS }
                ?.let { return it.token }
            // Each try can take a whole timeout; one after another they would hold requests for minutes.
            if ((mintFailedAt[id] ?: -1L) >= askedAt) return null
            val minted = runCatching { withToken { api.serverToken(it, id) } }.getOrNull()
            if (minted == null) {
                mintFailedAt[id] = android.os.SystemClock.elapsedRealtime()
                return null
            }
            val (token, expiresAt) = minted
            tokens[id] = CachedToken(token, expiresAt, System.currentTimeMillis())
            tokenStore?.saveAccountToken(url, token, expiresAt)
            return token
        }
    }

    /**
     * The id servers know this sign-in by. It rides in every account token, and
     * comes back as the origin of the changes this phone made.
     */
    fun accountDeviceId(): String? =
        _session.value
            ?.token
            ?.split('.')
            ?.getOrNull(1)
            ?.takeIf { it.isNotEmpty() }
            ?.let { "acct:$it" }

    /**
     * The address to use for [server]: iroh when it answers, otherwise the relay.
     * Null when neither answers, so the caller can say the server is offline.
     */
    suspend fun reachableAddress(server: AccountServer): String? = reachableAddress(server.addresses)

    /** The first of [addresses], in order, that answers. */
    suspend fun reachableAddress(addresses: List<String>): String? = withContext(Dispatchers.IO) { addresses.firstOrNull { healthy(it) } }

    /** True when any of [server]'s addresses answers right now. */
    suspend fun isOnline(server: AccountServer): Boolean = reachableAddress(server) != null

    private fun healthy(address: String): Boolean =
        runCatching {
            val base = resolveReachableUrl(address, onFailure = null).trimEnd('/')
            val call = probeClient.newBuilder().callTimeout(4, java.util.concurrent.TimeUnit.SECONDS).build()
            call.newCall(Request.Builder().url("$base/health").build()).execute().use { it.isSuccessful }
        }.getOrDefault(false)
}

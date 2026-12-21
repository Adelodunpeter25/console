package com.console.mobile.data.repo

import com.console.mobile.core.util.normalizeBackendUrl
import com.console.mobile.core.util.reachableUrl
import com.console.mobile.data.api.ApiException
import com.console.mobile.data.api.ConsoleApi
import com.console.mobile.data.local.TokenStore
import com.console.mobile.data.model.DeviceInfo
import com.console.mobile.data.model.GitHubTokenDto
import com.console.mobile.data.model.OAuthCallbackDto
import com.console.mobile.data.model.OAuthLoginUrlDto
import com.console.mobile.data.model.PLATFORM_ANDROID
import com.console.mobile.data.model.PairingData
import com.console.mobile.data.model.PairingGrantData
import com.console.mobile.data.model.PairingGrantRequest
import com.console.mobile.data.model.PairingRequest
import com.console.mobile.data.model.parsePairingUrl
import com.console.mobile.data.store.AuthStateHolder
import console.v1.GitHubAuthStatus
import console.v1.OAuthLoginUrlResponse
import console.v1.ProviderAuthStatus
import console.v1.ProviderCredentialStatus
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import okhttp3.OkHttpClient
import okhttp3.Request
import java.util.concurrent.TimeUnit

class AuthRepository(
    /** Pairing posts to an address it is given, so it needs no saved server. */
    private val pairingApi: ConsoleApi,
    private val servers: SettingsServers,
    private val authState: AuthStateHolder,
    private val tokenStore: TokenStore,
    private val scope: CoroutineScope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate),
) {
    /**
     * Exchange a pairing grant for a device token and persist it against the
     * server it came from. Pairing is per-server: the same app can be paired
     * to several environments without their tokens overwriting each other.
     */
    suspend fun pair(
        serverUrl: String,
        request: PairingRequest,
    ): PairingData =
        withContext(Dispatchers.IO) {
            val paired = pairingApi.pair(request)
            // The device is optional in the schema, so it is read defensively:
            // the token is what the client actually needs.
            val device = paired.device
            tokenStore.save(
                serverUrl,
                com.console.mobile.data.local.StoredServerAuth(
                    token = paired.token,
                    deviceId = device?.id.orEmpty(),
                    deviceName = device?.name.orEmpty(),
                    expiresAt = paired.expires_at,
                ),
            )
            paired
        }

    /**
     * Pair with a server using a host and a pairing code.
     *
     * This is the flow the Add Environment sheet drives: the operator
     * copies a host and a short code off the server (or scans the QR code
     * that carries both), and the phone exchanges the code for its own
     * credential.
     *
     * The token is stored against that host, so the app talks to the
     * server it just paired with from then on.
     */
    suspend fun pairWithCode(
        host: String,
        code: String,
        deviceName: String,
    ): PairingData =
        withContext(Dispatchers.IO) {
            val baseUrl =
                normalizeBackendUrl(host)
                    ?: throw ApiException("That host cannot be used.")
            val paired =
                pairingApi.pairWithUrl(
                    reachableUrl(baseUrl),
                    PairingRequest(
                        grant = code.trim(),
                        device_name = deviceName,
                        platform = PLATFORM_ANDROID,
                    ),
                )
            val device = paired.device
            tokenStore.save(
                baseUrl,
                com.console.mobile.data.local.StoredServerAuth(
                    token = paired.token,
                    deviceId = device?.id.orEmpty(),
                    deviceName = device?.name.orEmpty(),
                    expiresAt = paired.expires_at,
                ),
            )
            paired
        }

    /**
     * Pair with a server using a pasted pairing URL.
     *
     * The URL carries both the server's address and the one-time code, so
     * one paste is the whole connection. The request goes to the URL's own
     * address — the URL is the instruction, not whatever server the app
     * happens to be pointed at.
     *
     * The token is stored against that address, so the app talks to the
     * server it just paired with from then on.
     */
    suspend fun pairWithUrl(
        url: String,
        deviceName: String,
        platform: String,
    ): PairingData =
        withContext(Dispatchers.IO) {
            val parsed =
                parsePairingUrl(url).getOrElse { error ->
                    throw ApiException(error.message ?: "That is not a pairing URL.")
                }
            val paired =
                pairingApi.pairWithUrl(
                    reachableUrl(parsed.baseUrl),
                    PairingRequest(
                        grant = parsed.code,
                        device_name = deviceName,
                        platform = platform,
                    ),
                )
            val device = paired.device
            tokenStore.save(
                parsed.baseUrl,
                com.console.mobile.data.local.StoredServerAuth(
                    token = paired.token,
                    deviceId = device?.id.orEmpty(),
                    deviceName = device?.name.orEmpty(),
                    expiresAt = paired.expires_at,
                ),
            )
            paired
        }

    /**
     * Check that a server is reachable, using that server's own credential.
     *
     * The probe has to carry the token: a paired server answers 401 to a
     * request without its credential, so probing without the header would
     * report every paired server as unreachable.
     */
    suspend fun probeServer(url: String): ProbeResult =
        withContext(Dispatchers.IO) {
            val normalized = normalizeBackendUrl(url) ?: return@withContext ProbeResult.Unreachable
            try {
                val request =
                    Request
                        .Builder()
                        .url("${reachableUrl(normalized).trimEnd('/')}/api/projects")
                        .get()
                        .apply {
                            tokenStore.requestTokenFor(normalized)?.let { header("Authorization", "Bearer $it") }
                        }.build()
                val client =
                    OkHttpClient
                        .Builder()
                        .connectTimeout(6, TimeUnit.SECONDS)
                        .readTimeout(6, TimeUnit.SECONDS)
                        .callTimeout(6, TimeUnit.SECONDS)
                        .build()
                client.newCall(request).execute().use {
                    when {
                        it.isSuccessful -> ProbeResult.Reachable
                        it.code == 401 -> ProbeResult.NotPaired
                        else -> ProbeResult.Unreachable
                    }
                }
            } catch (_: Exception) {
                ProbeResult.Unreachable
            }
        }

    /** Forget one server's device credential (e.g. the server revoked us). */
    suspend fun unpair(serverUrl: String) =
        withContext(Dispatchers.IO) {
            tokenStore.clear(serverUrl)
        }

    suspend fun createPairingGrant(
        serverId: String,
        request: PairingGrantRequest,
    ): PairingGrantData =
        withContext(Dispatchers.IO) {
            servers.requireApi(serverId).createPairingGrant(request)
        }

    suspend fun listDevices(serverId: String): List<DeviceInfo> = withContext(Dispatchers.IO) { servers.requireApi(serverId).listAuthDevices() }

    suspend fun revokeDevice(
        serverId: String,
        id: String,
    ) = withContext(Dispatchers.IO) { servers.requireApi(serverId).revokeAuthDevice(id) }

    fun loadStatus(serverId: String) {
        val api = servers.api(serverId) ?: return
        scope.launch {
            authState.patch(serverId) { it.copy(loading = true, error = null) }
            try {
                val status = withContext(Dispatchers.IO) { api.getAuthStatus() }

                // Provider sub-messages are optional in proto; the server always
                // sends all four, but an absent one must still read as logged
                // out rather than crash the settings page.
                fun ProviderAuthStatus?.orLoggedOut(): ProviderAuthStatus = this ?: ProviderAuthStatus(logged_in = false)
                val antigravity = status.antigravity.orLoggedOut()
                val statusMap =
                    mapOf(
                        "antigravity" to antigravity,
                        "codex" to status.codex.orLoggedOut(),
                        "devin" to status.devin.orLoggedOut(),
                        "claude" to status.claude.orLoggedOut(),
                    )
                val projectIds =
                    mapOf(
                        "antigravity" to antigravity.configured_project_id,
                    )
                authState.patch(serverId) {
                    it.copy(
                        status = statusMap,
                        loading = false,
                        error = null,
                        projectIds = projectIds,
                        // Local-only on the server: a revoked token still reads
                        // connected until the next git failure or re-login.
                        // `connected` has explicit presence on
                        // the wire, so the not-reported default is null; every
                        // reader treats null as "not connected".
                        github = status.github ?: GitHubAuthStatus(),
                    )
                }
            } catch (e: Exception) {
                if (e is kotlinx.coroutines.CancellationException) throw e
                // Keep the last known status/projectIds. Overwriting them with
                // all-loggedOut made one transient 500 look like every provider
                // had been disconnected, and discarded a saved antigravity project.
                authState.patch(serverId) { it.copy(loading = false, error = e.message ?: "Failed to load auth status") }
            }
        }
    }

    suspend fun getLoginUrl(
        serverId: String,
        provider: String,
    ): OAuthLoginUrlResponse =
        withContext(Dispatchers.IO) {
            servers.requireApi(serverId).getLoginUrl(OAuthLoginUrlDto(provider = provider))
        }

    suspend fun submitCallback(
        serverId: String,
        provider: String,
        code: String,
        state: String? = null,
    ) {
        withContext(Dispatchers.IO) {
            servers.requireApi(serverId).handleCallback(OAuthCallbackDto(provider = provider, code = code, state = state))
        }
        loadStatus(serverId)
    }

    /**
     * Apply one account mutation and merge the response's post-mutation
     * status (accounts list, loggedIn/email) into the state map, so every
     * mutation updates the sheet without a second status round-trip.
     * Decision 2/4: activation is explicit; removing the active account
     * promotes the next-oldest server-side.
     */
    private suspend fun applyAccountMutation(
        serverId: String,
        provider: String,
        id: String,
        busyText: String,
        patch: suspend (ConsoleApi) -> console.v1.AccountMutationResponse,
    ) {
        val api = servers.requireApi(serverId)
        authState.patch(serverId) { it.copy(accountBusy = provider to id, error = null) }
        try {
            val mutated = withContext(Dispatchers.IO) { patch(api) }
            authState.patch(serverId) { st ->
                st.copy(
                    accountBusy = null,
                    error = null,
                    status =
                        (st.status ?: emptyMap()) +
                            (mutated.provider to (mutated.status ?: ProviderAuthStatus(logged_in = false))),
                )
            }
        } catch (e: Exception) {
            authState.patch(serverId) { it.copy(accountBusy = null, error = e.message ?: busyText) }
            throw e
        }
    }

    /** Activate one stored account (decision 2: explicit switching only). */
    suspend fun useAccount(
        serverId: String,
        provider: String,
        id: String,
    ) {
        applyAccountMutation(serverId, provider, id, "Failed to switch account") { api ->
            api.patchAccount(provider, id, active = true)
        }
    }

    /**
     * Remove one stored account. Deleting a provider's last account also
     * clears its legacy credential file, so the response may drop the row's
     * loggedIn to false entirely.
     */
    suspend fun removeAccount(
        serverId: String,
        provider: String,
        id: String,
    ) {
        applyAccountMutation(serverId, provider, id, "Failed to remove account") { api ->
            api.deleteAccount(provider, id)
        }
    }

    /**
     * Give an account a display name (the `label` field). The label is what
     * every account row shows instead of the raw email, so the name goes
     * with the account wherever it renders.
     */
    suspend fun renameAccount(
        serverId: String,
        provider: String,
        id: String,
        label: String,
    ) {
        applyAccountMutation(serverId, provider, id, "Failed to rename account") { api ->
            api.patchAccount(provider, id, label = label.trim())
        }
    }

    /**
     * Validate and store a GitHub personal access token so the server's git
     * (agent runs and terminals) can reach private repositories. The server
     * answers with the username only; the token is never kept here. Throws the
     * server's message on failure (invalid token, GitHub unreachable).
     */
    suspend fun connectGitHub(
        serverId: String,
        token: String,
    ) {
        val api = servers.requireApi(serverId)
        authState.patch(serverId) { it.copy(githubBusy = true) }
        try {
            val status = withContext(Dispatchers.IO) { api.connectGitHub(GitHubTokenDto(token.trim())) }
            authState.patch(serverId) { it.copy(github = status, githubBusy = false) }
        } catch (e: Exception) {
            authState.patch(serverId) { it.copy(githubBusy = false) }
            throw e
        }
    }

    /** Remove the stored GitHub token from the server. */
    suspend fun disconnectGitHub(serverId: String) {
        val api = servers.requireApi(serverId)
        authState.patch(serverId) { it.copy(githubBusy = true) }
        try {
            withContext(Dispatchers.IO) { api.disconnectGitHub() }
            authState.patch(serverId) { it.copy(github = GitHubAuthStatus(), githubBusy = false) }
        } catch (e: Exception) {
            authState.patch(serverId) { it.copy(githubBusy = false) }
            throw e
        }
    }

    /**
     * Read which providers have an API key stored. The response reports only
     * that a key exists and where it came from — the key itself lives on the
     * server and no endpoint will hand it back.
     */
    suspend fun loadProviderCredentials(serverId: String) {
        val api = servers.api(serverId) ?: return
        try {
            val statuses = withContext(Dispatchers.IO) { api.getProviderCredentials() }
            authState.patch(serverId) { it.copy(providerCredentials = statuses) }
        } catch (e: Exception) {
            if (e is kotlinx.coroutines.CancellationException) throw e
            // Status is decorative: a failure here must not block the page, and
            // a provider with no entry simply renders as "not connected".
            authState.patch(serverId) { it.copy(error = e.message ?: "Couldn't read provider credentials") }
        }
    }

    /**
     * Store an API key for a provider on the server.
     *
     * The key is handed straight to the server and dropped — keeping it would
     * mean holding the user's provider secret in app state for no benefit,
     * since nothing on this side ever needs to read it back.
     */
    suspend fun setProviderCredential(
        serverId: String,
        provider: String,
        apiKey: String,
    ) {
        val api = servers.requireApi(serverId)
        authState.patch(serverId) { it.copy(credentialsBusy = it.credentialsBusy + provider) }
        try {
            val response = withContext(Dispatchers.IO) { api.setProviderCredential(provider, apiKey) }
            authState.patch(serverId) {
                it.copy(
                    credentialsBusy = it.credentialsBusy - provider,
                    providerCredentials =
                        it.providerCredentials + (
                            provider to
                                ProviderCredentialStatus(
                                    configured = response.configured ?: true,
                                    source = response.source,
                                )
                        ),
                )
            }
        } catch (e: Exception) {
            authState.patch(serverId) { it.copy(credentialsBusy = it.credentialsBusy - provider) }
            throw e
        }
    }

    /** Remove a provider's stored key, falling back to whatever the server did before. */
    suspend fun clearProviderCredential(
        serverId: String,
        provider: String,
    ) {
        val api = servers.requireApi(serverId)
        authState.patch(serverId) { it.copy(credentialsBusy = it.credentialsBusy + provider) }
        try {
            val response = withContext(Dispatchers.IO) { api.clearProviderCredential(provider) }
            authState.patch(serverId) {
                it.copy(
                    credentialsBusy = it.credentialsBusy - provider,
                    providerCredentials =
                        it.providerCredentials + (
                            provider to
                                ProviderCredentialStatus(
                                    configured = response.configured ?: false,
                                    source = response.source,
                                )
                        ),
                )
            }
        } catch (e: Exception) {
            authState.patch(serverId) { it.copy(credentialsBusy = it.credentialsBusy - provider) }
            throw e
        }
    }

    /**
     * Read which speech-to-text accounts are configured. The status reports
     * each provider and where its key came from, never the key itself.
     */
    suspend fun loadSttStatus(serverId: String) {
        val api = servers.api(serverId) ?: return
        try {
            val status = withContext(Dispatchers.IO) { api.getSttStatus() }
            authState.patch(serverId) { it.copy(sttStatus = status) }
        } catch (e: Exception) {
            if (e is kotlinx.coroutines.CancellationException) throw e
            // Decorative like provider credentials above: a failed fetch must
            // not block the page, and the composer simply stays disabled.
            authState.patch(serverId) { it.copy(error = e.message ?: "Couldn't read speech-to-text status") }
        }
    }

    /**
     * Store one provider's key and make it active. The key is never returned,
     * so replacing a provider always needs all of its fields again; the key is
     * handed straight to the server and dropped, like the GitHub token above.
     */
    suspend fun setSttConfig(
        serverId: String,
        provider: String,
        accountId: String?,
        apiKey: String,
    ) {
        val api = servers.requireApi(serverId)
        authState.patch(serverId) { it.copy(sttBusy = true) }
        try {
            val response = withContext(Dispatchers.IO) { api.setSttConfig(provider, accountId, apiKey) }
            authState.patch(serverId) { it.copy(sttBusy = false, sttStatus = response.status ?: it.sttStatus) }
        } catch (e: Exception) {
            authState.patch(serverId) { it.copy(sttBusy = false) }
            throw e
        }
    }

    /** Make a stored provider active without sending its key again. */
    suspend fun setActiveSttProvider(
        serverId: String,
        provider: String,
    ) {
        val api = servers.requireApi(serverId)
        authState.patch(serverId) { it.copy(sttBusy = true) }
        try {
            val response = withContext(Dispatchers.IO) { api.setActiveSttProvider(provider) }
            authState.patch(serverId) { it.copy(sttBusy = false, sttStatus = response.status ?: it.sttStatus) }
        } catch (e: Exception) {
            authState.patch(serverId) { it.copy(sttBusy = false) }
            throw e
        }
    }

    /** Remove all stored accounts. Accounts supplied by the environment survive. */
    suspend fun clearSttConfig(serverId: String) {
        val api = servers.requireApi(serverId)
        authState.patch(serverId) { it.copy(sttBusy = true) }
        try {
            val response = withContext(Dispatchers.IO) { api.clearSttConfig() }
            authState.patch(serverId) { it.copy(sttBusy = false, sttStatus = response.status ?: it.sttStatus) }
        } catch (e: Exception) {
            authState.patch(serverId) { it.copy(sttBusy = false) }
            throw e
        }
    }

    /** Transcribe one recorded clip on a server. The audio is sent once and dropped. */
    suspend fun transcribeStt(
        serverId: String,
        audio: ByteArray,
        fileName: String,
        contentType: String,
    ): String = withContext(Dispatchers.IO) { servers.requireApi(serverId).transcribeStt(audio, fileName, contentType).text }

    suspend fun saveProjectId(
        serverId: String,
        provider: String,
        projectId: String?,
    ) {
        val api = servers.requireApi(serverId)
        authState.patch(serverId) { it.copy(savingProjectId = true, error = null) }
        try {
            withContext(Dispatchers.IO) {
                api.saveProjectId(provider, projectId?.trim()?.ifEmpty { null })
            }
            authState.patch(serverId) {
                it.copy(
                    savingProjectId = false,
                    projectIds = it.projectIds + (provider to projectId?.trim()?.ifEmpty { null }),
                )
            }
        } catch (e: Exception) {
            authState.patch(serverId) {
                it.copy(
                    savingProjectId = false,
                    error = e.message ?: "Failed to save project ID",
                )
            }
            throw e
        }
    }

    fun reset(serverId: String) {
        authState.patch(serverId) { it.copy(loggingIn = null, error = null) }
    }
}

/** A server that answers 401 is up but has not paired this device. */
enum class ProbeResult { Reachable, NotPaired, Unreachable }

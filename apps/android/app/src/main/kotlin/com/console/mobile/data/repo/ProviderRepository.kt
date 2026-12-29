package com.console.mobile.data.repo

import com.console.mobile.data.model.favoriteKey
import com.console.mobile.data.model.toRefMap
import com.console.mobile.data.store.ProviderStateHolder
import console.v1.Model
import console.v1.ModelFavorite
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull

/**
 * Providers, models, roles and favorites. Every call names the server it is
 * for: a chat's model picker uses the chat's server, and the Settings pages use
 * the server picked on the page.
 */
class ProviderRepository(
    private val servers: SettingsServers,
    private val providerState: ProviderStateHolder,
    private val scope: CoroutineScope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate),
) {
    /**
     * The provider catalog. Each provider's live model list is a request of its
     * own and is loaded where it is shown ([loadModels]); [withModels] refreshes
     * them all, for a picker that lists every provider.
     */
    fun loadProviders(
        serverId: String,
        withModels: Boolean = false,
    ) {
        val api = servers.api(serverId) ?: return
        scope.launch {
            providerState.setLoadingProviders(serverId, true)
            providerState.setError(serverId, null)
            try {
                val list = withContext(Dispatchers.IO) { api.getProviders() }
                providerState.setProviders(serverId, list)
                if (!withModels) return@launch
                list.forEach { entry ->
                    if (entry.name !in providerState.stateOf(serverId).modelsByProvider) {
                        providerState.setLoadingModel(serverId, entry.name, true)
                    }
                    launch(Dispatchers.IO) {
                        try {
                            val models = api.getProviderModels(entry.name)
                            providerState.setModels(serverId, entry.name, models)
                        } catch (_: Exception) {
                            providerState.setLoadingModel(serverId, entry.name, false)
                        }
                    }
                }
            } catch (e: Exception) {
                if (e is kotlinx.coroutines.CancellationException) throw e
                providerState.setLoadingProviders(serverId, false)
                providerState.setError(serverId, e.message ?: "Failed to load providers")
            }
        }
    }

    /** After a login, logout or key change: the old model list belongs to the old account. */
    fun onCredentialsChanged(
        serverId: String,
        providerId: String,
    ) {
        providerState.dropModels(serverId, providerId)
        loadProviders(serverId)
    }

    /** Provider that lists [modelId] on any server, for a bare `#model-id` in a prompt. */
    fun providerForModel(modelId: String): String? =
        providerState.slices.all.value.values.firstNotNullOfOrNull { state ->
            state.providers
                .firstOrNull { p ->
                    (state.modelsByProvider[p.name] ?: p.models).any { it.id == modelId }
                }?.name
        }

    suspend fun loadModels(
        serverId: String,
        providerId: String,
    ): List<Model> {
        val cached = providerState.stateOf(serverId).modelsByProvider[providerId]
        if (cached != null) return cached
        val api = servers.api(serverId) ?: return emptyList()

        providerState.setLoadingModel(serverId, providerId, true)
        providerState.setError(serverId, null)
        return try {
            val models = withContext(Dispatchers.IO) { api.getProviderModels(providerId) }
            providerState.setModels(serverId, providerId, models)
            models
        } catch (e: Exception) {
            if (e is kotlinx.coroutines.CancellationException) throw e
            providerState.setLoadingModel(serverId, providerId, false)
            providerState.setError(serverId, e.message ?: "Failed to load models")
            emptyList()
        }
    }

    fun loadApprovalModes(serverId: String) {
        if (providerState.stateOf(serverId).approvalModes.isNotEmpty()) return
        val api = servers.api(serverId) ?: return
        scope.launch {
            try {
                val modes = withContext(Dispatchers.IO) { api.getApprovalModes() }
                providerState.setApprovalModes(serverId, modes)
            } catch (_: Exception) {
            }
        }
    }

    fun loadSettings(serverId: String) {
        if (providerState.stateOf(serverId).loadingRoles) return
        val api = servers.api(serverId) ?: return
        scope.launch {
            providerState.setLoadingRoles(serverId, true)
            try {
                val settings = withContext(Dispatchers.IO) { api.getSettings() }
                providerState.setModelRoles(serverId, settings.model_roles?.toRefMap() ?: emptyMap())
            } catch (e: Exception) {
                if (e is kotlinx.coroutines.CancellationException) throw e
                providerState.setLoadingRoles(serverId, false)
                providerState.setRolesError(serverId, e.message ?: "Failed to load settings")
            }
        }
    }

    /** PATCH the given roles; a null reference clears that role. */
    suspend fun saveModelRoles(
        serverId: String,
        roles: Map<String, String?>,
    ): Boolean {
        val api = servers.api(serverId) ?: return false
        providerState.setSavingRoles(serverId, true)
        return try {
            val settings = withContext(Dispatchers.IO) { api.updateModelRoles(roles) }
            providerState.setModelRoles(serverId, settings.model_roles?.toRefMap() ?: emptyMap())
            providerState.setSavingRoles(serverId, false)
            true
        } catch (e: Exception) {
            if (e is kotlinx.coroutines.CancellationException) throw e
            providerState.setRolesError(serverId, e.message ?: "Failed to save model roles")
            false
        }
    }

    fun loadFavorites(serverId: String) {
        if (providerState.stateOf(serverId).loadingFavorites) return
        val api = servers.api(serverId) ?: return
        scope.launch {
            providerState.setLoadingFavorites(serverId, true)
            try {
                val favorites = withContext(Dispatchers.IO) { api.listFavorites() }
                providerState.setFavorites(serverId, favorites.mapTo(mutableSetOf()) { favoriteKey(it.provider, it.model_id) })
            } catch (_: Exception) {
                providerState.setLoadingFavorites(serverId, false)
            }
        }
    }

    /**
     * Star or unstar a model. The optimistic update keeps the star responsive;
     * a failure restores the previous value rather than leaving the UI lying.
     */
    suspend fun setFavorite(
        serverId: String,
        providerId: String,
        modelId: String,
        isFavorite: Boolean,
    ) {
        val api = servers.api(serverId) ?: return
        val key = favoriteKey(providerId, modelId)
        val before = providerState.stateOf(serverId).favorites
        providerState.setFavorites(serverId, if (isFavorite) before + key else before - key)
        try {
            withContext(Dispatchers.IO) {
                api.setFavorite(ModelFavorite(provider = providerId, model_id = modelId), isFavorite)
            }
        } catch (_: Exception) {
            providerState.setFavorites(serverId, before)
        }
    }

    fun resolveProvider(
        serverId: String?,
        modelId: String,
        fallback: String? = null,
    ): String? = providerState.resolveProvider(serverId, modelId, fallback)

    /**
     * The saved level if this model still offers it, else null so the server
     * falls back to the model's default. Switching models can leave a level
     * the new one doesn't list, which the server would reject for the run.
     */
    fun validThinkingLevel(
        serverId: String?,
        providerId: String?,
        modelId: String?,
        level: String?,
    ): String? {
        if (level.isNullOrBlank() || providerId.isNullOrBlank() || modelId.isNullOrBlank()) return null
        val state = providerState.stateOf(serverId)
        val models =
            state.modelsByProvider[providerId]
                ?: state.providers.firstOrNull { it.name == providerId }?.models
                ?: return level
        val model = models.firstOrNull { it.id == modelId } ?: return level
        return level.takeIf { it in model.supported_thinking_levels }
    }

    fun supportsImages(
        serverId: String?,
        providerId: String?,
        modelId: String?,
    ): Boolean {
        if (providerId.isNullOrBlank() || modelId.isNullOrBlank()) return true
        val state = providerState.stateOf(serverId)
        val models =
            state.modelsByProvider[providerId]
                ?: state.providers.firstOrNull { it.name == providerId }?.models
                ?: return true
        val model = models.firstOrNull { it.id == modelId } ?: return true
        return model.supports_images
    }

    /**
     * A model/provider restored from a synced draft, checked against the
     * server's catalog once it is loaded. An empty catalog means "not loaded
     * yet", not "no such model", so the call waits a bounded time for it to
     * arrive; if it never does (offline), the pick is kept unvalidated rather
     * than dropped. Returns the model with the provider it actually lives on,
     * or a null model when the loaded catalog lacks it (the pick falls back to
     * the server's default).
     */
    suspend fun awaitValidatedModel(
        serverId: String?,
        provider: String?,
        modelId: String?,
    ): Pair<String?, String?> {
        if (modelId.isNullOrBlank()) return provider to modelId
        val state =
            withTimeoutOrNull(CATALOG_WAIT_MS) {
                providerState.flowFor(serverId).first { it.providers.isNotEmpty() }
            } ?: return provider to modelId
        val listed = providerWith(state, modelId)
        val on =
            if (listed != null || serverId == null) {
                listed
            } else {
                // The catalog can lack a model only the provider's live list has.
                val asked = state.providers.filter { provider.isNullOrBlank() || it.name == provider }
                asked.forEach { loadModels(serverId, it.name) }
                val now = providerState.stateOf(serverId)
                // A list that would not load proves nothing about the pick.
                if (asked.any { it.name !in now.modelsByProvider }) return provider to modelId
                providerWith(now, modelId)
            } ?: return null to null
        return (on.name.takeIf { provider.isNullOrBlank() || it == provider } ?: provider) to modelId
    }

    private fun providerWith(
        state: com.console.mobile.data.store.ProviderState,
        modelId: String,
    ) = state.providers.firstOrNull { p -> (state.modelsByProvider[p.name] ?: p.models).any { it.id == modelId } }

    private companion object {
        const val CATALOG_WAIT_MS = 15_000L
    }
}

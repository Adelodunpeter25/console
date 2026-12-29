package com.console.mobile.data.store

import com.console.mobile.data.model.ApprovalModeOption
import console.v1.Model
import console.v1.ProviderCatalogEntry
import kotlinx.coroutines.flow.Flow

data class ProviderState(
    val providers: List<ProviderCatalogEntry> = emptyList(),
    val modelsByProvider: Map<String, List<Model>> = emptyMap(),
    val loadingProviders: Boolean = false,
    val loadingModels: Map<String, Boolean> = emptyMap(),
    val error: String? = null,
    val approvalModes: List<ApprovalModeOption> = emptyList(),
    val loadingApprovalModes: Boolean = false,
    /** Model roles ("vision", "smol") -> "provider/model" reference. */
    val modelRoles: Map<String, String> = emptyMap(),
    val loadingRoles: Boolean = false,
    val rolesLoaded: Boolean = false,
    val savingRoles: Boolean = false,
    val rolesError: String? = null,
    /** Starred models, keyed `"provider:modelId"` (desktop's key format). */
    val favorites: Set<String> = emptySet(),
    val loadingFavorites: Boolean = false,
)

/** Every server's provider catalog, models, roles and favorites, side by side. */
class ProviderStateHolder {
    val slices = PerServerState(ProviderState())

    fun stateOf(serverId: String?): ProviderState = slices.get(serverId)

    fun flowFor(serverId: String?): Flow<ProviderState> = slices.flowFor(serverId)

    fun patch(
        serverId: String,
        fn: (ProviderState) -> ProviderState,
    ) = slices.patch(serverId, fn)

    fun setProviders(
        serverId: String,
        v: List<ProviderCatalogEntry>,
    ) = patch(serverId) {
        it.copy(providers = v, loadingProviders = false, error = null)
    }

    fun setLoadingProviders(
        serverId: String,
        v: Boolean,
    ) = patch(serverId) { it.copy(loadingProviders = v) }

    fun setModels(
        serverId: String,
        providerId: String,
        models: List<Model>,
    ) = patch(serverId) {
        it.copy(modelsByProvider = it.modelsByProvider + (providerId to models), loadingModels = it.loadingModels + (providerId to false))
    }

    fun dropModels(
        serverId: String,
        providerId: String,
    ) = patch(serverId) { it.copy(modelsByProvider = it.modelsByProvider - providerId) }

    fun setLoadingModel(
        serverId: String,
        providerId: String,
        v: Boolean,
    ) = patch(serverId) {
        it.copy(
            loadingModels =
                it.loadingModels + (providerId to v),
        )
    }

    fun setApprovalModes(
        serverId: String,
        v: List<ApprovalModeOption>,
    ) = patch(serverId) {
        it.copy(approvalModes = v, loadingApprovalModes = false)
    }

    fun setError(
        serverId: String,
        e: String?,
    ) = patch(serverId) { it.copy(error = e) }

    fun setModelRoles(
        serverId: String,
        v: Map<String, String>,
    ) = patch(serverId) {
        it.copy(modelRoles = v, loadingRoles = false, rolesLoaded = true, rolesError = null)
    }

    fun setLoadingRoles(
        serverId: String,
        v: Boolean,
    ) = patch(serverId) { it.copy(loadingRoles = v, rolesLoaded = it.rolesLoaded || !v) }

    fun setSavingRoles(
        serverId: String,
        v: Boolean,
    ) = patch(serverId) { it.copy(savingRoles = v) }

    fun setRolesError(
        serverId: String,
        e: String?,
    ) = patch(serverId) { it.copy(rolesError = e, savingRoles = false) }

    fun setFavorites(
        serverId: String,
        v: Set<String>,
    ) = patch(serverId) { it.copy(favorites = v, loadingFavorites = false) }

    fun setLoadingFavorites(
        serverId: String,
        v: Boolean,
    ) = patch(serverId) { it.copy(loadingFavorites = v) }

    fun remove(serverId: String) = slices.remove(serverId)

    fun clear() = slices.clear()

    fun resolveProvider(
        serverId: String?,
        modelId: String,
        fallback: String?,
    ): String? {
        val s = stateOf(serverId)
        for (p in s.providers) {
            if ((s.modelsByProvider[p.name] ?: p.models).any { it.id == modelId }) return p.name
        }
        return fallback
    }
}

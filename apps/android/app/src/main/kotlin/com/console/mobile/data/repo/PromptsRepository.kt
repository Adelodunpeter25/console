package com.console.mobile.data.repo

import com.console.mobile.data.model.PromptUpdate
import com.console.mobile.data.store.PromptsStateHolder
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** Saved prompts: list / create / update / enable / delete on one server. */
class PromptsRepository(
    private val servers: SettingsServers,
    private val promptsState: PromptsStateHolder,
    private val scope: CoroutineScope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate),
) {
    fun loadPrompts(serverId: String) {
        val api = servers.api(serverId) ?: return
        scope.launch {
            promptsState.patch(serverId) { it.copy(loading = true, error = null) }
            try {
                val list = withContext(Dispatchers.IO) { api.getPrompts() }
                promptsState.patch(serverId) {
                    it.copy(prompts = list, loading = false, error = null)
                }
            } catch (e: Exception) {
                if (e is kotlinx.coroutines.CancellationException) throw e
                promptsState.patch(serverId) {
                    it.copy(loading = false, error = e.message ?: "Failed to load prompts")
                }
            }
        }
    }

    suspend fun savePrompt(
        serverId: String,
        name: String,
        content: String,
        projectId: String?,
        id: String? = null,
    ): Boolean {
        val api = servers.api(serverId) ?: return false
        promptsState.patch(serverId) { it.copy(error = null) }
        if (id != null) busy(serverId, id, true)
        try {
            val scopedId = projectId?.takeIf { it.isNotBlank() }
            val clear = id != null &&
                !promptsState.entry(serverId, id)?.project_id.isNullOrBlank() &&
                scopedId == null
            val payload = PromptUpdate(
                name = name.trim(),
                content = content.trim(),
                projectId = scopedId,
                clearProjectId = clear,
            )
            withContext(Dispatchers.IO) {
                if (id != null) api.updatePrompt(id, payload)
                else api.createPrompt(payload.name!!, payload.content!!, scopedId)
            }
            loadPrompts(serverId)
            return true
        } catch (e: Exception) {
            if (e is kotlinx.coroutines.CancellationException) throw e
            promptsState.patch(serverId) {
                it.copy(error = e.message ?: "Failed to save prompt")
            }
            return false
        } finally {
            if (id != null) busy(serverId, id, false)
        }
    }

    fun setEnabled(serverId: String, id: String, enabled: Boolean) {
        val api = servers.api(serverId) ?: return
        scope.launch {
            busy(serverId, id, true)
            try {
                withContext(Dispatchers.IO) {
                    api.updatePrompt(id, PromptUpdate(enabled = enabled))
                }
                loadPrompts(serverId)
            } catch (e: Exception) {
                if (e is kotlinx.coroutines.CancellationException) throw e
                promptsState.patch(serverId) {
                    it.copy(error = e.message ?: "Failed to update prompt")
                }
            } finally {
                busy(serverId, id, false)
            }
        }
    }

    fun deletePrompt(serverId: String, id: String) {
        val api = servers.api(serverId) ?: return
        scope.launch {
            busy(serverId, id, true)
            try {
                withContext(Dispatchers.IO) { api.deletePrompt(id) }
                loadPrompts(serverId)
            } catch (e: Exception) {
                if (e is kotlinx.coroutines.CancellationException) throw e
                promptsState.patch(serverId) {
                    it.copy(error = e.message ?: "Failed to delete prompt")
                }
            } finally {
                busy(serverId, id, false)
            }
        }
    }

    private fun busy(serverId: String, id: String, active: Boolean) {
        promptsState.patch(serverId) { state ->
            val ids = if (active) state.busyPromptIds + id else state.busyPromptIds - id
            state.copy(busyPromptIds = ids)
        }
    }
}

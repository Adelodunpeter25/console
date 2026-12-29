package com.console.mobile.data.repo

import com.console.mobile.data.model.PromptUpdate
import com.console.mobile.data.store.PromptsStateHolder
import com.squareup.moshi.Moshi
import com.squareup.wire.WireJsonAdapterFactory
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import console.v1.Prompt as PromptProto

/** Saved prompts: list / create / update / enable / delete on one server. */
class PromptsRepository(
    private val servers: SettingsServers,
    private val promptsState: PromptsStateHolder,
    private val scope: CoroutineScope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate),
) {
    private val promptAdapter by lazy {
        Moshi
            .Builder()
            .add(WireJsonAdapterFactory())
            .build()
            .adapter(PromptProto::class.java)
    }

    private fun merge(
        serverId: String,
        prompt: PromptProto,
    ) {
        promptsState.patch(serverId) { state ->
            val list = state.prompts.toMutableList()
            val index = list.indexOfFirst { it.id == prompt.id }
            if (index >= 0) list[index] = prompt else list.add(prompt)
            state.copy(prompts = list.sortedWith(compareBy({ it.created_at }, { it.name })))
        }
    }

    private fun remove(
        serverId: String,
        id: String,
    ) {
        promptsState.patch(serverId) { state ->
            state.copy(prompts = state.prompts.filterNot { it.id == id })
        }
    }

    /** Apply a prompt event from the bus without refetching the list. */
    fun applyPromptEvent(
        serverId: String,
        id: String,
        op: String,
        data: String?,
    ) {
        if (op == "deleted") {
            remove(serverId, id)
            return
        }
        val prompt = data?.let { promptAdapter.fromJson(it) } ?: return
        merge(serverId, prompt)
    }

    fun applyLocalPrompt(
        serverId: String,
        prompt: PromptProto,
    ) = merge(serverId, prompt)

    fun applyLocalDelete(
        serverId: String,
        id: String,
    ) = remove(serverId, id)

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
            val clear =
                id != null &&
                    !promptsState.entry(serverId, id)?.project_id.isNullOrBlank() &&
                    scopedId == null
            val payload =
                PromptUpdate(
                    name = name.trim(),
                    content = content.trim(),
                    projectId = scopedId,
                    clearProjectId = clear,
                )
            val saved =
                withContext(Dispatchers.IO) {
                    if (id != null) {
                        api.updatePrompt(id, payload)
                    } else {
                        api.createPrompt(payload.name!!, payload.content!!, scopedId)
                    }
                }
            applyLocalPrompt(serverId, saved)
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

    fun setEnabled(
        serverId: String,
        id: String,
        enabled: Boolean,
    ) {
        // Flip the tapped row now; the saved prompt below replaces it, or a failure reverts it.
        val started = promptsState.stateOf(serverId).toggles.begin(id, enabled)
        promptsState.patch(serverId) { state ->
            state.copy(
                prompts =
                    state.prompts.map { prompt ->
                        if (prompt.id == id) prompt.copy(enabled = enabled) else prompt
                    },
            )
        }
        if (!started) return
        scope.launch { runToggle(serverId, id, enabled) }
    }

    /** Send one prompt toggle, then start the queued one, if any. */
    private suspend fun runToggle(
        serverId: String,
        id: String,
        enabled: Boolean,
    ) {
        val api = servers.api(serverId) ?: run {
            promptsState.patch(serverId) { it.copy(error = "That server is no longer saved.") }
            nextToggle(serverId)
            return
        }
        try {
            val updated = withContext(Dispatchers.IO) { api.updatePrompt(id, PromptUpdate(enabled = enabled)) }
            applyLocalPrompt(serverId, updated)
        } catch (e: Exception) {
            if (e is kotlinx.coroutines.CancellationException) throw e
            promptsState.patch(serverId) { state ->
                state.copy(
                    error = e.message ?: "Failed to update prompt",
                    // Undo the tap; the list from the server wins.
                    prompts = state.prompts.map { prompt -> if (prompt.id == id) prompt.copy(enabled = !enabled) else prompt },
                )
            }
        }
        nextToggle(serverId)
    }

    private fun nextToggle(serverId: String) {
        val next = promptsState.stateOf(serverId).toggles.finish() ?: return
        scope.launch { runToggle(serverId, next.first, next.second) }
    }

    fun deletePrompt(
        serverId: String,
        id: String,
    ) {
        val api = servers.api(serverId) ?: return
        scope.launch {
            busy(serverId, id, true)
            try {
                withContext(Dispatchers.IO) { api.deletePrompt(id) }
                applyLocalDelete(serverId, id)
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

    private fun busy(
        serverId: String,
        id: String,
        active: Boolean,
    ) {
        promptsState.patch(serverId) { state ->
            val ids = if (active) state.busyPromptIds + id else state.busyPromptIds - id
            state.copy(busyPromptIds = ids)
        }
    }
}

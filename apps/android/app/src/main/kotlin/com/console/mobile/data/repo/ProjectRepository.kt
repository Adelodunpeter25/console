package com.console.mobile.data.repo

import com.console.mobile.data.api.ConsoleApi
import com.console.mobile.data.api.JobProgress
import com.console.mobile.data.api.ServerConnections
import com.console.mobile.data.local.PreferencesStore
import com.console.mobile.data.store.AppStateHolder
import com.console.mobile.data.store.EnvironmentsStateHolder
import com.console.mobile.data.store.ProjectStateHolder
import console.v1.ProjectInfo
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * Projects: the list, add, clone, delete, and the connected GitHub account's repos.
 * Add, clone and the GitHub list act on the server they are given; delete acts
 * on the server that lists the project.
 */
class ProjectRepository(
    private val router: ChatServerRouter,
    private val connections: ServerConnections,
    private val environmentsState: EnvironmentsStateHolder,
    private val projectState: ProjectStateHolder,
    private val appState: AppStateHolder,
    private val preferencesStore: PreferencesStore,
    private val scope: CoroutineScope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate),
) {
    private fun apiOf(serverId: String): ConsoleApi = router.apiForServer(serverId) ?: error("That server is no longer saved.")

    /** Refresh every server's projects. A server that cannot be reached keeps what it had. */
    fun loadProjects() {
        val envs = environmentsState.state.value.environments
        connections.sync(envs)
        for (env in envs) {
            val connection = connections.upsert(env)
            scope.launch {
                try {
                    val list = withContext(Dispatchers.IO) { connection.api.getProjects() }
                    projectState.setServerProjects(env.id, list)
                } catch (e: Exception) {
                    if (e is kotlinx.coroutines.CancellationException) throw e
                }
            }
        }
    }

    suspend fun addProject(
        serverId: String,
        path: String,
    ): ProjectInfo =
        withContext(Dispatchers.IO) {
            val proj = apiOf(serverId).addProject(path)
            withContext(Dispatchers.Main.immediate) {
                projectState.addProject(serverId, proj)
            }
            proj
        }

    suspend fun initProject(
        serverId: String,
        name: String,
        parentDir: String,
    ): ProjectInfo =
        withContext(Dispatchers.IO) {
            val proj = apiOf(serverId).initProject(name, parentDir)
            withContext(Dispatchers.Main.immediate) {
                projectState.addProject(serverId, proj)
            }
            proj
        }

    /** Repos of the connected GitHub account, for the pickers' GitHub section. */
    suspend fun listGithubRepos(
        serverId: String,
        page: Int,
    ): List<com.console.mobile.data.model.GithubRepo> =
        withContext(Dispatchers.IO) {
            apiOf(serverId).getGithubRepos(page)
        }

    /**
     * Clone a GitHub repo on the server (into the server's projects root when
     * [parentDir] is empty) and register it, so the pickers can select it like
     * any other project. A second tap on the same repo fails with the server's
     * "target folder already exists" error — the project registered on the
     * first tap is then selectable from the regular list.
     */
    suspend fun cloneProject(
        serverId: String,
        url: String,
        parentDir: String = "",
        name: String? = null,
        onProgress: (JobProgress) -> Unit = {},
    ): ProjectInfo =
        withContext(Dispatchers.IO) {
            val proj = apiOf(serverId).cloneProject(url, parentDir, name, onProgress)
            withContext(Dispatchers.Main.immediate) {
                projectState.addProject(serverId, proj)
            }
            proj
        }

    /** A clone running on a server; [progress] is null until git reports a phase. */
    data class RepoClone(
        val label: String,
        val progress: JobProgress? = null,
    )

    private val _clones = MutableStateFlow<Map<String, RepoClone>>(emptyMap())

    /** The clone in flight per server, so a reopened picker still shows it. */
    val clones: StateFlow<Map<String, RepoClone>> = _clones.asStateFlow()

    /** Clone in the background, one at a time per server. It carries on when the picker closes. */
    fun startClone(
        serverId: String,
        label: String,
        url: String,
        parentDir: String = "",
        name: String? = null,
        onDone: (Result<ProjectInfo>) -> Unit,
    ) {
        if (serverId in _clones.value) return
        _clones.update { it + (serverId to RepoClone(label)) }
        scope.launch {
            val result =
                try {
                    Result.success(
                        cloneProject(serverId, url, parentDir, name) { progress ->
                            _clones.update { it + (serverId to RepoClone(label, progress)) }
                        },
                    )
                } catch (e: Exception) {
                    Result.failure(e)
                }
            _clones.update { it - serverId }
            onDone(result)
        }
    }

    suspend fun deleteProject(projectId: String) =
        withContext(Dispatchers.IO) {
            val owner =
                projectState.state.value.projectsByServer.entries
                    .firstOrNull { (_, list) -> list.any { it.id == projectId } }
                    ?.key
                    ?: error("No server lists that project.")
            apiOf(owner).deleteProject(projectId)
            withContext(Dispatchers.Main.immediate) {
                projectState.removeProject(projectId)
                if (appState.state.value.selectedProjectId == projectId) {
                    appState.setSelectedProjectId(null)
                }
                if (preferencesStore.lastChatProjectId == projectId) {
                    preferencesStore.lastChatProjectId = null
                }
            }
        }
}

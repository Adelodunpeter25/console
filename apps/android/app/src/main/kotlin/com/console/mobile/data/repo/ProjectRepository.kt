package com.console.mobile.data.repo

import com.console.mobile.data.api.ConsoleApi
import com.console.mobile.data.api.ServerConnections
import console.v1.ProjectInfo
import com.console.mobile.data.store.AppStateHolder
import com.console.mobile.data.store.EnvironmentsStateHolder
import com.console.mobile.data.store.ProjectStateHolder
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * Projects: the list, add, clone, delete, and the connected GitHub account's repos.
 * Add, clone and delete act on one server, named by [serverForNewChat] until the
 * screens that call them pick a server themselves.
 */
class ProjectRepository(
    private val router: ChatServerRouter,
    private val connections: ServerConnections,
    private val environmentsState: EnvironmentsStateHolder,
    private val projectState: ProjectStateHolder,
    private val appState: AppStateHolder,
    private val scope: CoroutineScope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate),
) {
    private fun targetServer(): String = router.serverForNewChat() ?: error("No server is saved")
    private fun targetApi(): ConsoleApi = router.apiForServer(targetServer()) ?: error("No server is saved")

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

    suspend fun addProject(path: String): ProjectInfo = withContext(Dispatchers.IO) {
        val serverId = targetServer()
        val proj = targetApi().addProject(path)
        withContext(Dispatchers.Main.immediate) {
            projectState.addProject(serverId, proj)
        }
        proj
    }

    /** Repos of the connected GitHub account, for the pickers' GitHub section. */
    suspend fun listGithubRepos(): List<com.console.mobile.data.model.GithubRepo> = withContext(Dispatchers.IO) {
        targetApi().getGithubRepos()
    }

    /**
     * Clone a GitHub repo on the server (into the server's projects root when
     * [parentDir] is empty) and register it, so the pickers can select it like
     * any other project. A second tap on the same repo fails with the server's
     * "target folder already exists" error — the project registered on the
     * first tap is then selectable from the regular list.
     */
    suspend fun cloneProject(url: String, parentDir: String = "", name: String? = null): ProjectInfo = withContext(Dispatchers.IO) {
        val serverId = targetServer()
        val proj = targetApi().cloneProject(url, parentDir, name)
        withContext(Dispatchers.Main.immediate) {
            projectState.addProject(serverId, proj)
        }
        proj
    }

    suspend fun deleteProject(projectId: String) = withContext(Dispatchers.IO) {
        val owner = projectState.state.value.projectsByServer.entries
            .firstOrNull { (_, list) -> list.any { it.id == projectId } }?.key ?: targetServer()
        (router.apiForServer(owner) ?: targetApi()).deleteProject(projectId)
        withContext(Dispatchers.Main.immediate) {
            projectState.removeProject(projectId)
            if (appState.state.value.selectedProjectId == projectId) {
                appState.setSelectedProjectId(null)
            }
        }
    }
}

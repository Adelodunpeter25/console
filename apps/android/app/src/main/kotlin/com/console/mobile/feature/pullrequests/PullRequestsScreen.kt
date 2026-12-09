package com.console.mobile.feature.pullrequests

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.console.mobile.AppContainer
import com.console.mobile.ui.components.common.new.ActionButton
import com.console.mobile.ui.components.common.new.BaseSheet
import com.console.mobile.ui.components.common.new.EmptyView
import com.console.mobile.ui.components.common.new.HeaderIconButton
import com.console.mobile.ui.components.common.new.LoadingState
import com.console.mobile.ui.components.common.new.OptionRow
import com.console.mobile.ui.components.common.new.PageBottomPadding
import com.console.mobile.ui.components.common.new.PageHeader
import com.console.mobile.ui.components.common.new.SearchInput
import com.console.mobile.ui.components.common.new.TabPill
import com.console.mobile.ui.components.common.new.TintPill
import com.console.mobile.ui.theme.NewTheme
import console.v1.PullRequestSummary
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.GitPullRequest
import io.github.lyxnx.compose.ui.tablericons.outline.Refresh

private enum class Scope(val wire: String, val label: String) {
    Mine("mine", "Mine"),
    Review("review", "Review requested"),
    Repo("repo", "Project"),
}

private enum class StateFilter(val wire: String, val label: String) {
    Open("open", "Open"),
    Merged("merged", "Merged"),
    Closed("closed", "Closed"),
}

/** Pull requests across the repos the connected GitHub token can see, filtered like github.com. */
@Composable
fun PullRequestsScreen(
    onOpen: (serverId: String, pr: PullRequestSummary) -> Unit,
    modifier: Modifier = Modifier,
) {
    val repo = AppContainer.pullRequestRepository
    val serverId = remember { AppContainer.settingsServers.defaultId() }
    val projects by AppContainer.projectStateHolder.state.collectAsStateWithLifecycle()

    var scopeFilter by remember { mutableStateOf(Scope.Mine) }
    var stateFilter by remember { mutableStateOf(StateFilter.Open) }
    var draftOnly by remember { mutableStateOf(false) }
    var checks by remember { mutableStateOf<String?>(null) }
    var review by remember { mutableStateOf<String?>(null) }
    var query by remember { mutableStateOf("") }
    var projectId by remember { mutableStateOf<String?>(null) }
    var pickProject by remember { mutableStateOf(false) }

    var rows by remember { mutableStateOf<List<PullRequestSummary>?>(null) }
    var error by remember { mutableStateOf<String?>(null) }
    var loading by remember { mutableStateOf(false) }
    var reload by remember { mutableStateOf(0) }

    val allProjects = projects.allProjects
    LaunchedEffect(scopeFilter, allProjects.size) {
        if (scopeFilter == Scope.Repo && projectId == null) projectId = allProjects.firstOrNull()?.id
    }

    LaunchedEffect(serverId, scopeFilter, stateFilter, draftOnly, projectId, reload) {
        val id = serverId ?: return@LaunchedEffect
        if (scopeFilter == Scope.Repo && projectId == null) {
            rows = emptyList()
            return@LaunchedEffect
        }
        loading = true
        error = null
        repo.list(id, scopeFilter.wire, stateFilter.wire, projectId.takeIf { scopeFilter == Scope.Repo }, if (draftOnly) true else null)
            .onSuccess { rows = it }
            .onFailure {
                error = it.message ?: "Could not load pull requests"
                rows = null
            }
        loading = false
    }

    val visible = remember(rows, checks, review, query) {
        val q = query.trim().lowercase()
        rows.orEmpty().filter { pr ->
            (checks == null || pr.checks_state == checks) &&
                (review == null || pr.review_decision == review) &&
                (q.isEmpty() || listOf(pr.title, pr.author, pr.head_ref_name, pr.repo_name).any { it.lowercase().contains(q) })
        }
    }

    Column(modifier = modifier.fillMaxSize().background(NewTheme.Background)) {
        PageHeader(
            title = "Pull requests",
            actions = { HeaderIconButton(TablerIcons.Outline.Refresh, "Refresh", { reload++ }) },
        )
        Column(
            modifier = Modifier.padding(horizontal = 16.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            SearchInput(value = query, onValueChange = { query = it }, modifier = Modifier.fillMaxWidth(), placeholder = "Filter by title, author or branch")
            Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Scope.entries.forEach { s ->
                    val label = if (s == Scope.Repo && scopeFilter == s) allProjects.firstOrNull { it.id == projectId }?.name ?: s.label else s.label
                    TabPill(label, scopeFilter == s) {
                        if (s == Scope.Repo && scopeFilter == s) pickProject = true else scopeFilter = s
                    }
                }
            }
            Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                StateFilter.entries.forEach { s -> TabPill(s.label, stateFilter == s) { stateFilter = s } }
                Box(Modifier.size(1.dp, 36.dp).background(NewTheme.Divider).align(Alignment.CenterVertically))
                TabPill("Draft", draftOnly) { draftOnly = !draftOnly }
                TabPill("Checks failing", checks == "failing") { checks = if (checks == "failing") null else "failing" }
                TabPill("Checks passing", checks == "passing") { checks = if (checks == "passing") null else "passing" }
                TabPill("Approved", review == "APPROVED") { review = if (review == "APPROVED") null else "APPROVED" }
                TabPill("Changes requested", review == "CHANGES_REQUESTED") { review = if (review == "CHANGES_REQUESTED") null else "CHANGES_REQUESTED" }
            }
        }
        Box(Modifier.padding(top = 10.dp).fillMaxWidth().height(1.dp).background(NewTheme.Divider))

        when {
            serverId == null -> EmptyView("No server", description = "Add a server to see its pull requests.", icon = TablerIcons.Outline.GitPullRequest)
            loading && rows == null -> LoadingState("Loading pull requests")
            error != null -> EmptyView(
                title = "Could not load pull requests",
                description = error,
                icon = TablerIcons.Outline.GitPullRequest,
                iconTint = NewTheme.Danger,
                action = { ActionButton("Retry", { reload++ }) },
            )
            visible.isEmpty() -> EmptyView(
                title = "No pull requests",
                description = "Nothing matches these filters.",
                icon = TablerIcons.Outline.GitPullRequest,
            )
            else -> LazyColumn(
                modifier = Modifier.fillMaxSize(),
                contentPadding = PaddingValues(bottom = PageBottomPadding),
            ) {
                items(visible, key = { "${it.repo_owner}/${it.repo_name}#${it.number}" }) { pr ->
                    PullRequestRow(pr, showRepo = scopeFilter != Scope.Repo, onClick = { onOpen(serverId, pr) })
                }
            }
        }
    }

    if (pickProject) {
        BaseSheet(onDismiss = { pickProject = false }, title = "Project") {
            allProjects.forEach { p ->
                OptionRow(title = p.name, selected = p.id == projectId, onClick = { projectId = p.id; pickProject = false })
            }
        }
    }
}

@Composable
private fun PullRequestRow(pr: PullRequestSummary, showRepo: Boolean, onClick: () -> Unit) {
    Column(
        modifier = Modifier.fillMaxWidth().clickable(onClick = onClick).padding(horizontal = 16.dp, vertical = 14.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Row(verticalAlignment = Alignment.Top, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            Icon(
                TablerIcons.Outline.GitPullRequest, contentDescription = pr.state,
                tint = prStateTint(pr), modifier = Modifier.padding(top = 2.dp).size(18.dp),
            )
            Text(
                pr.title, color = NewTheme.TextPrimary, fontSize = 16.sp, fontWeight = FontWeight.SemiBold,
                maxLines = 2, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f),
            )
        }
        Text(
            buildString {
                if (showRepo) append(prRepoName(pr)).append(" · ")
                append("#${pr.number} · ${pr.author} · ${prTimeAgo(pr.updated_at)}")
            },
            color = NewTheme.TextMuted, fontSize = 12.sp, maxLines = 1, overflow = TextOverflow.Ellipsis,
            modifier = Modifier.padding(start = 28.dp),
        )
        Row(
            modifier = Modifier.padding(start = 28.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            if (pr.status_label.isNotBlank()) TintPill(pr.status_label, statusTint(pr), verticalPadding = 2.dp)
            checksLabel(pr.checks_state)?.takeIf { it != pr.status_label }?.let { TintPill(it, checksTint(pr.checks_state), verticalPadding = 2.dp) }
            Box(Modifier.weight(1f))
            pr.additions?.let { Text("+$it", color = NewTheme.Success, fontSize = 12.sp) }
            pr.deletions?.let { Text("-$it", color = NewTheme.Danger, fontSize = 12.sp) }
        }
    }
}

private fun statusTint(pr: PullRequestSummary) = when {
    pr.review_decision == "CHANGES_REQUESTED" -> NewTheme.Danger
    pr.review_decision == "APPROVED" -> NewTheme.Success
    else -> prStateTint(pr)
}

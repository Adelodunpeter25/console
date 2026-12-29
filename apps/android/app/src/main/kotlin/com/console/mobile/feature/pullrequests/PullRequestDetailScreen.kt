package com.console.mobile.feature.pullrequests

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.console.mobile.AppContainer
import com.console.mobile.SharedNative
import com.console.mobile.core.util.openInBrowser
import com.console.mobile.feature.chat.DiffView
import com.console.mobile.feature.chat.markdown.CustomMarkdown
import com.console.mobile.ui.components.FileIcon
import com.console.mobile.ui.components.common.new.ActionButton
import com.console.mobile.ui.components.common.new.ActionButtonKind
import com.console.mobile.ui.components.common.new.BaseSheet
import com.console.mobile.ui.components.common.new.BlurredBottomBar
import com.console.mobile.ui.components.common.new.EmptyView
import com.console.mobile.ui.components.common.new.HeaderIconButton
import com.console.mobile.ui.components.common.new.OptionRow
import com.console.mobile.ui.components.common.new.PageHeader
import com.console.mobile.ui.components.common.new.PageHeaderHeight
import com.console.mobile.ui.components.common.new.ProvideHazeState
import com.console.mobile.ui.components.common.new.SkeletonBlock
import com.console.mobile.ui.components.common.new.TintPill
import com.console.mobile.ui.theme.ConsoleMonoFamily
import com.console.mobile.ui.theme.NewTheme
import console.v1.PullRequestCommit
import console.v1.PullRequestDetail
import console.v1.PullRequestFile
import dev.chrisbanes.haze.hazeSource
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.ChevronDown
import io.github.lyxnx.compose.ui.tablericons.outline.ChevronRight
import io.github.lyxnx.compose.ui.tablericons.outline.CircleCheck
import io.github.lyxnx.compose.ui.tablericons.outline.CircleX
import io.github.lyxnx.compose.ui.tablericons.outline.Clock
import io.github.lyxnx.compose.ui.tablericons.outline.ExternalLink
import io.github.lyxnx.compose.ui.tablericons.outline.FileDiff
import io.github.lyxnx.compose.ui.tablericons.outline.GitCommit
import io.github.lyxnx.compose.ui.tablericons.outline.GitPullRequest
import io.github.lyxnx.compose.ui.tablericons.outline.Message
import io.github.lyxnx.compose.ui.tablericons.outline.Terminal2
import io.github.lyxnx.compose.ui.tablericons.outline.UserCheck
import kotlinx.coroutines.launch
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.time.format.DateTimeFormatter

@Composable
fun PullRequestDetailScreen(
    serverId: String,
    owner: String,
    repo: String,
    number: Int,
    onBack: () -> Unit,
    onOpenSession: (String) -> Unit = {},
    onOpenFiles: () -> Unit = {},
    modifier: Modifier = Modifier,
) {
    val repository = AppContainer.pullRequestRepository
    var detail by remember { mutableStateOf<PullRequestDetail?>(repository.cachedDetail(serverId, owner, repo, number)) }
    var error by remember { mutableStateOf<String?>(null) }
    var reload by remember { mutableStateOf(0) }
    val context = LocalContext.current
    var mergeSheet by remember { mutableStateOf(false) }
    var commitsSheet by remember { mutableStateOf(false) }
    var checksSheet by remember { mutableStateOf(false) }
    var reviewsSheet by remember { mutableStateOf(false) }
    var commentsSheet by remember { mutableStateOf(false) }
    var sessionsSheet by remember { mutableStateOf(false) }
    var merged by remember { mutableStateOf<String?>(null) }
    var mergeError by remember { mutableStateOf<String?>(null) }
    var merging by remember { mutableStateOf(false) }
    var markingReady by remember { mutableStateOf(false) }

    LaunchedEffect(serverId, owner, repo, number, reload) {
        error = null
        repository
            .detail(serverId, owner, repo, number)
            .onSuccess { detail = it }
            .onFailure { error = it.message ?: "Could not load this pull request" }
    }

    val summary = detail?.summary
    val density = LocalDensity.current
    var barHeight by remember { mutableStateOf(0.dp) }
    val showMergeBar = summary?.state == "open" && merged == null
    ProvideHazeState { hazeState ->
        Box(modifier = modifier.fillMaxSize().background(NewTheme.Background)) {
            val d = detail
            when {
                d != null && summary != null -> {
                    Box(Modifier.fillMaxSize().hazeSource(state = hazeState)) {
                        OverviewPage(
                            d = d,
                            merged = merged,
                            bottomPadding = if (showMergeBar) barHeight else 0.dp,
                            onChecks = { checksSheet = true },
                            onReviews = { reviewsSheet = true },
                            onComments = { commentsSheet = true },
                            onFiles = onOpenFiles,
                            onCommits = { commitsSheet = true },
                            onSessions = {
                                val only = d.linked_sessions.singleOrNull()
                                if (only != null) onOpenSession(only.id) else sessionsSheet = true
                            },
                        )
                    }
                    if (showMergeBar) {
                        MergeBar(
                            modifier =
                                Modifier
                                    .align(Alignment.BottomCenter)
                                    .onSizeChanged { barHeight = with(density) { it.height.toDp() } },
                            d = d,
                            merging = merging,
                            markingReady = markingReady,
                            error = mergeError,
                            onMerge = { mergeSheet = true },
                            onMarkReady = {
                                markingReady = true
                                mergeError = null
                                AppContainer.actionScope.launch {
                                    repository
                                        .markReady(serverId, owner, repo, number)
                                        .onSuccess { reload++ }
                                        .onFailure { mergeError = it.message ?: "Could not mark ready" }
                                    markingReady = false
                                }
                            },
                        )
                    }
                }

                error != null -> {
                    EmptyView(
                        title = "Could not load pull request",
                        modifier = Modifier.padding(top = PageHeaderHeight),
                        description = error,
                        icon = TablerIcons.Outline.GitPullRequest,
                        iconTint = NewTheme.Danger,
                        action = { ActionButton("Retry", { reload++ }) },
                    )
                }

                else -> {
                    Box(Modifier.padding(top = PageHeaderHeight)) { DetailSkeleton() }
                }
            }
            PageHeader(
                title = "#$number",
                subtitle = "$owner/$repo",
                onBack = onBack,
                blurred = true,
                modifier = Modifier.align(Alignment.TopCenter),
                actions = {
                    summary?.url?.takeIf { it.isNotBlank() }?.let {
                        HeaderIconButton(TablerIcons.Outline.ExternalLink, "Open on GitHub", { openInBrowser(context, it) })
                    }
                },
            )
        }
    }

    val d = detail ?: return
    if (mergeSheet) {
        BaseSheet(onDismiss = { mergeSheet = false }, title = "Merge pull request") {
            d.allowed_merge_methods.forEach { method ->
                OptionRow(
                    title = mergeLabel(method),
                    subtitle = mergeHint(method),
                    onClick = {
                        if (merging) return@OptionRow
                        merging = true
                        mergeError = null
                        mergeSheet = false
                        AppContainer.actionScope.launch {
                            repository
                                .merge(serverId, owner, repo, number, method, d.head_ref_oid)
                                .onSuccess {
                                    merged = it.method
                                    reload++
                                }.onFailure { mergeError = it.message ?: "Merge failed" }
                            merging = false
                        }
                    },
                )
            }
        }
    }
    if (commitsSheet) {
        BaseSheet(onDismiss = { commitsSheet = false }, title = "Commits", scrollable = false) {
            CommitList(d.commits)
        }
    }
    if (reviewsSheet) {
        BaseSheet(onDismiss = { reviewsSheet = false }, title = "Reviews", scrollable = false) {
            ActivityList(d, reviewsOnly = true)
        }
    }
    if (commentsSheet) {
        BaseSheet(onDismiss = { commentsSheet = false }, title = "Activity", scrollable = false) {
            ActivityList(d)
        }
    }
    if (checksSheet) {
        BaseSheet(onDismiss = { checksSheet = false }, title = "Checks") {
            d.checks.forEach { c ->
                OptionRow(
                    title = c.name,
                    subtitle = c.conclusion.ifBlank { c.status }.replace('_', ' '),
                    leading = {
                        Box(
                            Modifier
                                .padding(end = 12.dp)
                                .size(9.dp)
                                .clip(CircleShape)
                                .background(checkTint(c)),
                        )
                    },
                    onClick = {},
                )
            }
        }
    }
    if (sessionsSheet) {
        BaseSheet(onDismiss = { sessionsSheet = false }, title = "Sessions") {
            d.linked_sessions.forEach { session ->
                OptionRow(
                    title = session.title,
                    subtitle = if (session.settled_at != null) "Settled" else null,
                    onClick = {
                        sessionsSheet = false
                        onOpenSession(session.id)
                    },
                )
            }
        }
    }
}

private fun mergeLabel(method: String) =
    when (method) {
        "squash" -> "Squash and merge"
        "rebase" -> "Rebase and merge"
        else -> "Create a merge commit"
    }

private fun mergeHint(method: String) =
    when (method) {
        "squash" -> "Combine all commits into one"
        "rebase" -> "Replay commits onto the base branch"
        else -> "Keep every commit with a merge commit"
    }

@Composable
private fun MergeBar(
    modifier: Modifier,
    d: PullRequestDetail,
    merging: Boolean,
    markingReady: Boolean,
    error: String?,
    onMerge: () -> Unit,
    onMarkReady: () -> Unit,
) {
    BlurredBottomBar(modifier = modifier) {
        Column(
            Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 10.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            error?.let { Text(it, color = NewTheme.Danger, fontSize = 13.sp) }
            if (d.merge_state == "draft") {
                ActionButton(
                    text = if (markingReady) "Marking ready…" else "Ready for review",
                    onClick = onMarkReady,
                    loading = markingReady,
                    kind = ActionButtonKind.Primary,
                    modifier = Modifier.fillMaxWidth(),
                )
            } else {
                ActionButton(
                    text = if (merging) "Merging…" else "Merge pull request",
                    onClick = onMerge,
                    loading = merging,
                    enabled = d.merge_state == "ready" && d.allowed_merge_methods.isNotEmpty(),
                    kind = ActionButtonKind.Primary,
                    modifier = Modifier.fillMaxWidth(),
                )
            }
        }
    }
}

@Composable
private fun OverviewPage(
    d: PullRequestDetail,
    merged: String?,
    bottomPadding: Dp,
    onChecks: () -> Unit,
    onReviews: () -> Unit,
    onComments: () -> Unit,
    onFiles: () -> Unit,
    onCommits: () -> Unit,
    onSessions: () -> Unit,
) {
    val s = d.summary ?: return
    LazyColumn(
        modifier = Modifier.fillMaxSize(),
        contentPadding =
            androidx.compose.foundation.layout
                .PaddingValues(start = 16.dp, end = 16.dp, top = PageHeaderHeight + 8.dp, bottom = bottomPadding + 24.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        item {
            Text(s.title, color = NewTheme.TextPrimary, fontSize = 22.sp, fontWeight = FontWeight.Bold, lineHeight = 28.sp)
        }
        item {
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    TintPill(
                        if (merged != null) "Merged" else s.state.replaceFirstChar { it.uppercase() },
                        if (merged != null) NewTheme.VisualSeries[4] else prStateTint(s),
                    )
                    if (s.status_label.isNotBlank()) TintPill(s.status_label, NewTheme.TextSecondary)
                    Text("${s.author} · ${prTimeAgo(s.updated_at)}", color = NewTheme.TextMuted, fontSize = 13.sp)
                }
                Text(
                    "${s.head_ref_name} → ${s.base_ref_name}",
                    color = NewTheme.TextSecondary,
                    fontSize = 13.sp,
                    fontFamily = ConsoleMonoFamily,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
        item {
            Column(Modifier.fillMaxWidth().clip(RoundedCornerShape(NewTheme.FieldRadius)).background(NewTheme.Card)) {
                if (d.checks.isNotEmpty()) {
                    val tints = d.checks.map(::checkTint)
                    val failed = tints.count { it == NewTheme.Danger }
                    val running = tints.count { it == NewTheme.Warning }
                    val total = if (d.checks.size == 1) "1 check" else "${d.checks.size} checks"
                    OverviewRow(
                        icon =
                            when {
                                failed > 0 -> TablerIcons.Outline.CircleX
                                running > 0 -> TablerIcons.Outline.Clock
                                else -> TablerIcons.Outline.CircleCheck
                            },
                        tint =
                            when {
                                failed > 0 -> NewTheme.Danger
                                running > 0 -> NewTheme.Warning
                                else -> NewTheme.Success
                            },
                        title =
                            when {
                                failed > 0 -> "$failed of $total failed"
                                running > 0 -> "$running of $total running"
                                else -> "$total completed"
                            },
                        subtitle = d.checks.joinToString { it.name },
                        onClick = onChecks,
                    )
                    RowDivider()
                }
                val review = d.reviews.lastOrNull { it.state == "APPROVED" || it.state == "CHANGES_REQUESTED" }
                OverviewRow(
                    icon = TablerIcons.Outline.UserCheck,
                    tint = review?.let { reviewTint(it.state) } ?: NewTheme.TextSecondary,
                    title = review?.let { "${reviewLabel(it.state)} by ${it.author}" } ?: "No approval yet",
                    subtitle = review?.let { prTimeAgo(it.submitted_at) } ?: "Reviews: ${d.reviews.size}",
                    onClick = onReviews,
                )
                RowDivider()
                OverviewRow(
                    icon = TablerIcons.Outline.FileDiff,
                    tint = NewTheme.TextSecondary,
                    title = if (s.changed_files == 1) "1 file changed" else "${s.changed_files} files changed",
                    subtitle =
                        buildAnnotatedString {
                            withStyle(SpanStyle(color = NewTheme.Success)) { append("+${s.additions ?: 0}") }
                            append("  ")
                            withStyle(SpanStyle(color = NewTheme.Danger)) { append("−${s.deletions ?: 0}") }
                        },
                    onClick = onFiles,
                )
                RowDivider()
                val latest = d.commits.lastOrNull()
                if (latest != null) {
                    val count = if (d.commits.size >= COMMITS_LIMIT) "$COMMITS_LIMIT+" else "${d.commits.size}"
                    OverviewRow(
                        icon = TablerIcons.Outline.GitCommit,
                        tint = NewTheme.TextSecondary,
                        title = if (d.commits.size == 1) "1 commit" else "$count commits",
                        subtitle = "Latest: ${prTimeAgo(latest.committed_at)} · ${latest.message}",
                        onClick = onCommits,
                    )
                    RowDivider()
                }
                val comments = "${d.comments.size}${if (d.comments_has_more) "+" else ""}"
                OverviewRow(
                    icon = TablerIcons.Outline.Message,
                    tint = NewTheme.TextSecondary,
                    title = if (comments == "1") "1 comment" else "$comments comments",
                    subtitle = d.comments.lastOrNull()?.let { "${it.author} · ${prTimeAgo(it.created_at)}" } ?: "No comments yet",
                    onClick = onComments,
                )
                if (d.linked_sessions.isNotEmpty()) {
                    RowDivider()
                    OverviewRow(
                        icon = TablerIcons.Outline.Terminal2,
                        tint = NewTheme.TextSecondary,
                        title = d.linked_sessions.singleOrNull()?.title ?: "${d.linked_sessions.size} sessions",
                        subtitle = if (d.linked_sessions.size == 1) "Linked session" else "Linked sessions",
                        onClick = onSessions,
                    )
                }
            }
        }
        item {
            if (d.body.isBlank()) {
                Text("No description provided.", color = NewTheme.TextMuted, fontSize = 14.sp)
            } else {
                CustomMarkdown(content = d.body)
            }
        }
    }
}

@Composable
private fun OverviewRow(
    icon: ImageVector,
    tint: Color,
    title: String,
    subtitle: CharSequence,
    onClick: () -> Unit,
) {
    Row(
        Modifier.fillMaxWidth().clickable(onClick = onClick).padding(horizontal = 14.dp, vertical = 13.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Icon(icon, null, tint = tint, modifier = Modifier.size(20.dp))
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(title, color = NewTheme.TextPrimary, fontSize = 14.sp, fontWeight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(
                subtitle as? AnnotatedString ?: AnnotatedString(subtitle.toString()),
                color = NewTheme.TextMuted,
                fontSize = 12.sp,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        Icon(TablerIcons.Outline.ChevronRight, null, tint = NewTheme.TextMuted, modifier = Modifier.size(16.dp))
    }
}

@Composable
private fun RowDivider() {
    Box(
        Modifier
            .fillMaxWidth()
            .padding(start = 46.dp)
            .height(1.dp)
            .background(NewTheme.Divider),
    )
}

private fun checkTint(c: console.v1.PullRequestCheck): Color =
    when {
        c.conclusion == "success" || c.status == "success" -> NewTheme.Success
        c.conclusion == "failure" || c.status == "failure" -> NewTheme.Danger
        c.status == "completed" -> NewTheme.TextMuted
        else -> NewTheme.Warning
    }

private fun reviewLabel(state: String) =
    when (state) {
        "APPROVED" -> "Approved"
        "CHANGES_REQUESTED" -> "Changes requested"
        "COMMENTED" -> "Commented"
        "DISMISSED" -> "Dismissed"
        else -> "Pending"
    }

private fun reviewTint(state: String) =
    when (state) {
        "APPROVED" -> NewTheme.Success
        "CHANGES_REQUESTED" -> NewTheme.Danger
        else -> NewTheme.TextSecondary
    }

@Composable
private fun ActivityList(
    d: PullRequestDetail,
    reviewsOnly: Boolean = false,
) {
    val entries =
        remember(d, reviewsOnly) {
            (
                d.reviews
                    .filter { it.body.isNotBlank() || it.state != "COMMENTED" }
                    .map { Triple(it.author, "${reviewLabel(it.state)}", it.body to it.submitted_at) } +
                    (if (reviewsOnly) emptyList() else d.comments).map { Triple(it.author, "commented", it.body to it.created_at) }
            ).sortedBy { it.third.second }
        }
    if (entries.isEmpty()) {
        EmptyView(if (reviewsOnly) "No reviews yet" else "No activity yet", description = "Reviews and comments show up here.", icon = TablerIcons.Outline.GitPullRequest)
        return
    }
    LazyColumn(
        modifier = Modifier.fillMaxWidth().heightIn(max = 520.dp),
        contentPadding =
            androidx.compose.foundation.layout
                .PaddingValues(16.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        items(entries.size, key = { i -> "${entries[i].first}-${entries[i].third.second}-$i" }) { i ->
            val (author, verb, rest) = entries[i]
            Column(
                Modifier
                    .fillMaxWidth()
                    .clip(RoundedCornerShape(NewTheme.FieldRadius))
                    .background(NewTheme.Card)
                    .padding(14.dp),
                verticalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text(author, color = NewTheme.TextPrimary, fontSize = 14.sp, fontWeight = FontWeight.SemiBold)
                    Text("$verb · ${prTimeAgo(rest.second)}", color = NewTheme.TextMuted, fontSize = 12.sp)
                }
                if (rest.first.isNotBlank()) CustomMarkdown(content = rest.first)
            }
        }
    }
}

/** The server sends at most this many commits. */
private const val COMMITS_LIMIT = 100

@Composable
private fun CommitList(commits: List<PullRequestCommit>) {
    // Newest first; the server sends them oldest first.
    val days = remember(commits) { commits.asReversed().groupBy { commitDay(it.committed_at) }.toList() }
    LazyColumn(Modifier.fillMaxWidth().heightIn(max = 520.dp)) {
        days.forEach { (day, rows) ->
            item(key = "day-$day") {
                Text(
                    day,
                    color = NewTheme.TextMuted,
                    fontSize = 12.sp,
                    fontWeight = FontWeight.SemiBold,
                    modifier = Modifier.padding(start = 4.dp, top = 10.dp, bottom = 4.dp),
                )
            }
            items(rows.size, key = { rows[it].sha }) { CommitRow(rows[it]) }
        }
    }
}

@Composable
private fun CommitRow(commit: PullRequestCommit) {
    Row(
        Modifier.fillMaxWidth().padding(horizontal = 4.dp, vertical = 10.dp),
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Box(Modifier.size(28.dp).clip(CircleShape).background(NewTheme.Card), contentAlignment = Alignment.Center) {
            Text(commit.author.take(2).uppercase(), color = NewTheme.TextPrimary, fontSize = 11.sp, fontWeight = FontWeight.SemiBold)
        }
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
            Text(commit.message, color = NewTheme.TextPrimary, fontSize = 14.sp, fontWeight = FontWeight.Medium, lineHeight = 19.sp)
            Text(
                buildAnnotatedString {
                    append("${commit.author} · ${prTimeAgo(commit.committed_at)}")
                    val checks =
                        when (commit.checks_state) {
                            "passing" -> "✓ passed" to NewTheme.Success
                            "failing" -> "✕ failed" to NewTheme.Danger
                            "pending" -> "● running" to NewTheme.Warning
                            else -> null
                        }
                    if (checks != null) {
                        append(" · ")
                        withStyle(SpanStyle(color = checks.second)) { append(checks.first) }
                    }
                },
                color = NewTheme.TextMuted,
                fontSize = 12.sp,
            )
        }
    }
}

private fun commitDay(iso: String): String {
    val day =
        runCatching { Instant.parse(iso).atZone(ZoneId.systemDefault()).toLocalDate() }.getOrNull()
            ?: return "Earlier"
    val today = LocalDate.now()
    return when (day) {
        today -> "Today"
        today.minusDays(1) -> "Yesterday"
        else -> day.format(DateTimeFormatter.ofPattern("MMM d, yyyy"))
    }
}

/** How many rows from the end of the files list the next page is requested. */
private const val FILES_PREFETCH_ROWS = 10

@Composable
fun PullRequestFilesScreen(
    serverId: String,
    owner: String,
    repo: String,
    number: Int,
    onBack: () -> Unit,
) {
    ProvideHazeState { hazeState ->
        Box(Modifier.fillMaxSize().background(NewTheme.Background)) {
            Box(Modifier.fillMaxSize().hazeSource(state = hazeState)) { CodeTab(serverId, owner, repo, number) }
            PageHeader(
                title = "Files changed",
                subtitle = "$owner/$repo #$number",
                onBack = onBack,
                blurred = true,
                modifier = Modifier.align(Alignment.TopCenter),
            )
        }
    }
}

@Composable
private fun CodeTab(
    serverId: String,
    owner: String,
    repo: String,
    number: Int,
) {
    val repository = AppContainer.pullRequestRepository
    // Only this tab asks for the changed files, so a pull request nobody opens the code of never costs them.
    val state = remember(serverId, owner, repo, number) { FilesPager(repository, serverId, owner, repo, number) }
    var open by remember { mutableStateOf<String?>(null) }
    val listState = rememberLazyListState()

    LaunchedEffect(state) { state.loadMore() }
    // Ask for the next page while the reader is still a screen from the end.
    val nearEnd by remember(listState, state.files.size) {
        derivedStateOf {
            val last =
                listState.layoutInfo.visibleItemsInfo
                    .lastOrNull()
                    ?.index ?: -1
            state.files.isNotEmpty() && last >= state.files.size - FILES_PREFETCH_ROWS
        }
    }
    LaunchedEffect(nearEnd, state.files.size) { if (nearEnd) state.loadMore() }

    when {
        state.files.isEmpty() && state.error != null -> {
            EmptyView(
                "Could not load files",
                modifier = Modifier.padding(top = PageHeaderHeight),
                description = state.error,
                icon = TablerIcons.Outline.GitPullRequest,
                iconTint = NewTheme.Danger,
            )
        }

        state.files.isEmpty() && (state.loading || !state.requested) -> {
            Box(Modifier.padding(top = PageHeaderHeight)) { FilesSkeleton() }
        }

        state.files.isEmpty() -> {
            EmptyView("No changed files", modifier = Modifier.padding(top = PageHeaderHeight), icon = TablerIcons.Outline.GitPullRequest)
        }

        else -> {
            LazyColumn(
                state = listState,
                modifier = Modifier.fillMaxSize(),
                contentPadding =
                    androidx.compose.foundation.layout
                        .PaddingValues(start = 16.dp, end = 16.dp, top = PageHeaderHeight + 16.dp, bottom = 16.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                items(state.files.size, key = { state.files[it].filename }, contentType = { "file-card" }) { i ->
                    val f = state.files[i]
                    FileCard(serverId, owner, repo, number, f, expanded = open == f.filename, onToggle = {
                        open =
                            if (open == f.filename) null else f.filename
                    })
                }
                if (state.hasMore || state.loading) item(key = "files-more", contentType = "file-skeleton") { FileRowSkeleton() }
                state.error?.let { message ->
                    item(
                        key = "files-error",
                    ) { Text(message, color = NewTheme.Danger, fontSize = 13.sp, modifier = Modifier.padding(8.dp)) }
                }
            }
        }
    }
}

/** The changed files of one pull request, a page at a time. Page one is served from the cache when there is one. */
private class FilesPager(
    private val repository: com.console.mobile.data.repo.PullRequestRepository,
    private val serverId: String,
    private val owner: String,
    private val repo: String,
    private val number: Int,
) {
    var files by mutableStateOf<List<PullRequestFile>>(emptyList())
        private set
    var cursor by mutableStateOf<String?>(null)
        private set
    var hasMore by mutableStateOf(true)
        private set
    var loading by mutableStateOf(false)
        private set
    var requested by mutableStateOf(false)
        private set
    var error by mutableStateOf<String?>(null)
        private set

    suspend fun loadMore() {
        if (loading || (requested && !hasMore)) return
        loading = true
        requested = true
        error = null
        val page = cursor
        val cached = repository.cachedFiles(serverId, owner, repo, number, page)
        if (cached != null) apply(cached)
        repository
            .files(serverId, owner, repo, number, page)
            .onSuccess { if (cached == null) apply(it) }
            .onFailure { if (cached == null) error = it.message ?: "Could not load the changed files" }
        loading = false
    }

    private fun apply(page: console.v1.PullRequestFilesResponse) {
        files = files + page.files
        hasMore = page.has_more
        cursor = page.cursor.takeIf { page.has_more && it.isNotEmpty() }
    }
}

@Composable
private fun FileRowSkeleton() {
    Row(
        Modifier
            .fillMaxWidth()
            .clip(
                RoundedCornerShape(NewTheme.FieldRadius),
            ).background(NewTheme.Card)
            .padding(horizontal = 14.dp, vertical = 14.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        SkeletonBlock(width = 16.dp, height = 16.dp, radius = 4.dp)
        SkeletonBlock(modifier = Modifier.weight(1f), height = 13.dp, radius = 4.dp)
        SkeletonBlock(width = 32.dp, height = 12.dp, radius = 4.dp)
    }
}

@Composable
private fun FilesSkeleton() {
    Column(Modifier.fillMaxSize().padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        repeat(9) { FileRowSkeleton() }
    }
}

@Composable
private fun DetailSkeleton() {
    Column(Modifier.fillMaxSize().padding(horizontal = 16.dp, vertical = 12.dp), verticalArrangement = Arrangement.spacedBy(14.dp)) {
        SkeletonBlock(height = 24.dp, radius = 6.dp)
        SkeletonBlock(modifier = Modifier.fillMaxWidth(0.6f), height = 24.dp, radius = 6.dp)
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            SkeletonBlock(width = 56.dp, height = 22.dp, radius = 11.dp)
            SkeletonBlock(width = 84.dp, height = 22.dp, radius = 11.dp)
            SkeletonBlock(width = 120.dp, height = 16.dp, radius = 4.dp)
        }
        Column(
            Modifier
                .fillMaxWidth()
                .clip(RoundedCornerShape(NewTheme.FieldRadius))
                .background(NewTheme.Card)
                .padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(14.dp),
        ) {
            repeat(4) { SkeletonBlock(modifier = Modifier.fillMaxWidth(1f - it * 0.12f), height = 14.dp, radius = 4.dp) }
        }
        SkeletonBlock(width = 100.dp, height = 14.dp, radius = 4.dp)
        repeat(3) { SkeletonBlock(modifier = Modifier.fillMaxWidth(1f - it * 0.18f), height = 14.dp, radius = 4.dp) }
    }
}

@Composable
private fun FileCard(
    serverId: String,
    owner: String,
    repo: String,
    number: Int,
    f: PullRequestFile,
    expanded: Boolean,
    onToggle: () -> Unit,
) {
    Column(Modifier.fillMaxWidth().clip(RoundedCornerShape(NewTheme.FieldRadius)).background(NewTheme.Card)) {
        Row(
            Modifier.fillMaxWidth().clickable(onClick = onToggle).padding(horizontal = 14.dp, vertical = 12.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Icon(
                if (expanded) TablerIcons.Outline.ChevronDown else TablerIcons.Outline.ChevronRight,
                null,
                tint = NewTheme.TextMuted,
                modifier = Modifier.size(16.dp),
            )
            FileIcon(filename = f.filename, iconKey = f.icon_key?.ifBlank { null }, sizeDp = 16)
            Text(
                f.filename,
                color = NewTheme.TextPrimary,
                fontSize = 13.sp,
                fontFamily = ConsoleMonoFamily,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f),
            )
            f.additions?.let { Text("+$it", color = NewTheme.Success, fontSize = 12.sp) }
            f.deletions?.let { Text("-$it", color = NewTheme.Danger, fontSize = 12.sp) }
        }
        if (expanded) FileDiffBody(serverId, owner, repo, number, f.filename)
    }
}

@Composable
private fun FileDiffBody(
    serverId: String,
    owner: String,
    repo: String,
    number: Int,
    path: String,
) {
    var diff by remember(path) { mutableStateOf<SharedNative.Diff?>(null) }
    var note by remember(path) { mutableStateOf<String?>(null) }
    LaunchedEffect(path) {
        val repository = AppContainer.pullRequestRepository
        val cached = repository.cachedDiff(serverId, owner, repo, number, path)
        val result = if (cached != null) Result.success(cached) else repository.fileDiff(serverId, owner, repo, number, path)
        result
            .onSuccess { r ->
                if (r.too_large) {
                    note = "This diff is too large to show here."
                } else {
                    diff = SharedNative.diffFromParsed(r.parsed_diff)
                }
            }.onFailure { note = it.message ?: "Could not load the diff" }
    }
    Box(Modifier.fillMaxWidth().background(NewTheme.Output).padding(vertical = 4.dp)) {
        val d = diff
        when {
            note != null -> Text(note!!, color = NewTheme.TextMuted, fontSize = 13.sp, modifier = Modifier.padding(14.dp))
            d == null -> Text("Loading…", color = NewTheme.TextMuted, fontSize = 13.sp, modifier = Modifier.padding(14.dp))
            else -> DiffView(diff = d, filePath = path, showFileHeader = false)
        }
    }
}

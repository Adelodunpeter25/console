package com.console.mobile.feature.pullrequests

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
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
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.console.mobile.AppContainer
import com.console.mobile.SharedNative
import com.console.mobile.core.util.openInBrowser
import com.console.mobile.feature.chat.DiffView
import com.console.mobile.feature.chat.markdown.CustomMarkdown
import com.console.mobile.ui.components.common.new.ActionButton
import com.console.mobile.ui.components.common.new.ActionButtonKind
import com.console.mobile.ui.components.common.new.BaseSheet
import com.console.mobile.ui.components.common.new.EmptyView
import com.console.mobile.ui.components.common.new.HeaderIconButton
import com.console.mobile.ui.components.common.new.OptionRow
import com.console.mobile.ui.components.common.new.PageHeader
import com.console.mobile.ui.components.common.new.SkeletonBlock
import com.console.mobile.ui.components.common.new.TabPill
import com.console.mobile.ui.components.common.new.TintPill
import com.console.mobile.ui.theme.ConsoleMonoFamily
import com.console.mobile.ui.theme.NewTheme
import console.v1.PullRequestDetail
import console.v1.PullRequestFile
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.ChevronDown
import io.github.lyxnx.compose.ui.tablericons.outline.ChevronRight
import io.github.lyxnx.compose.ui.tablericons.outline.ExternalLink
import io.github.lyxnx.compose.ui.tablericons.outline.GitPullRequest
import kotlinx.coroutines.launch

private enum class DetailTab(
    val label: String,
) {
    Summary("Summary"),
    Timeline("Timeline"),
    Code("Code"),
}

@Composable
fun PullRequestDetailScreen(
    serverId: String,
    owner: String,
    repo: String,
    number: Int,
    onBack: () -> Unit,
    onOpenSession: (String) -> Unit = {},
    modifier: Modifier = Modifier,
) {
    val repository = AppContainer.pullRequestRepository
    val context = LocalContext.current
    var detail by remember { mutableStateOf<PullRequestDetail?>(repository.cachedDetail(serverId, owner, repo, number)) }
    var error by remember { mutableStateOf<String?>(null) }
    var reload by remember { mutableStateOf(0) }
    var tab by remember { mutableStateOf(DetailTab.Summary) }
    var mergeSheet by remember { mutableStateOf(false) }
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
    Column(modifier = modifier.fillMaxSize().background(NewTheme.Background)) {
        PageHeader(
            title = "#$number",
            subtitle = "$owner/$repo",
            onBack = onBack,
            actions = {
                summary?.url?.takeIf { it.isNotBlank() }?.let {
                    HeaderIconButton(TablerIcons.Outline.ExternalLink, "Open on GitHub", { openInBrowser(context, it) })
                }
            },
        )
        val d = detail
        when {
            d != null && summary != null -> {
                Row(
                    Modifier.padding(horizontal = 16.dp, vertical = 4.dp),
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) { DetailTab.entries.forEach { t -> TabPill(t.label, tab == t) { tab = t } } }
                Box(Modifier.weight(1f)) {
                    when (tab) {
                        DetailTab.Summary -> SummaryTab(d, merged, onOpenSession)
                        DetailTab.Timeline -> TimelineTab(d)
                        DetailTab.Code -> CodeTab(serverId, owner, repo, number)
                    }
                }
                if (summary.state == "open" && merged == null) {
                    MergeBar(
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
                    description = error,
                    icon = TablerIcons.Outline.GitPullRequest,
                    iconTint = NewTheme.Danger,
                    action = { ActionButton("Retry", { reload++ }) },
                )
            }

            else -> {
                DetailSkeleton()
            }
        }
    }

    val d = detail
    if (mergeSheet && d != null) {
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
    d: PullRequestDetail,
    merging: Boolean,
    markingReady: Boolean,
    error: String?,
    onMerge: () -> Unit,
    onMarkReady: () -> Unit,
) {
    val ready = d.merge_state == "ready"
    val draft = d.merge_state == "draft"
    Column(
        Modifier.fillMaxWidth().background(NewTheme.Background).padding(horizontal = 16.dp, vertical = 10.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        error?.let { Text(it, color = NewTheme.Danger, fontSize = 13.sp) }
        if (!ready && !draft && d.merge_blocker.isNotBlank()) {
            Text(d.merge_blocker, color = NewTheme.Warning, fontSize = 13.sp)
        }
        if (draft) {
            ActionButton(
                text = if (markingReady) "Marking ready…" else "Ready for review",
                onClick = onMarkReady,
                loading = markingReady,
                kind = ActionButtonKind.Primary,
                modifier = Modifier.fillMaxWidth(),
            )
            return@Column
        }
        ActionButton(
            text =
                when {
                    merging -> "Merging…"
                    d.merge_state == "checking" -> "Checking mergeability…"
                    ready -> "Merge"
                    else -> "Cannot merge yet"
                },
            onClick = onMerge,
            loading = merging,
            enabled = ready && d.allowed_merge_methods.isNotEmpty(),
            kind = ActionButtonKind.Primary,
            modifier = Modifier.fillMaxWidth(),
        )
    }
}

@Composable
private fun SummaryTab(
    d: PullRequestDetail,
    merged: String?,
    onOpenSession: (String) -> Unit = {},
) {
    val s = d.summary ?: return
    LazyColumn(
        modifier = Modifier.fillMaxSize(),
        contentPadding =
            androidx.compose.foundation.layout
                .PaddingValues(start = 16.dp, end = 16.dp, top = 8.dp, bottom = 24.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        item {
            Text(s.title, color = NewTheme.TextPrimary, fontSize = 22.sp, fontWeight = FontWeight.Bold, lineHeight = 28.sp)
        }
        item {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                TintPill(
                    if (merged !=
                        null
                    ) {
                        "Merged"
                    } else {
                        s.state.replaceFirstChar { it.uppercase() }
                    },
                    if (merged !=
                        null
                    ) {
                        NewTheme.VisualSeries[4]
                    } else {
                        prStateTint(s)
                    },
                )
                if (s.status_label.isNotBlank()) TintPill(s.status_label, NewTheme.TextSecondary)
                Text("${s.author} · ${prTimeAgo(s.updated_at)}", color = NewTheme.TextMuted, fontSize = 13.sp)
            }
        }
        item {
            Column(
                Modifier
                    .fillMaxWidth()
                    .clip(RoundedCornerShape(NewTheme.FieldRadius))
                    .background(NewTheme.Card)
                    .padding(16.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                PropRow("Branch") {
                    Text(
                        "${s.head_ref_name} → ${s.base_ref_name}",
                        color = NewTheme.TextPrimary,
                        fontSize = 13.sp,
                        fontFamily = ConsoleMonoFamily,
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
                PropRow("Changes") {
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        Text("+${s.additions ?: 0}", color = NewTheme.Success, fontSize = 13.sp)
                        Text("-${s.deletions ?: 0}", color = NewTheme.Danger, fontSize = 13.sp)
                        Text("${s.changed_files} files", color = NewTheme.TextMuted, fontSize = 13.sp)
                    }
                }
                PropRow("Reviews") {
                    if (d.reviews.isEmpty()) {
                        Text("No reviews yet", color = NewTheme.TextMuted, fontSize = 13.sp)
                    } else {
                        Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                            d.reviews.forEach { r ->
                                Text("${r.author} · ${reviewLabel(r.state)}", color = reviewTint(r.state), fontSize = 13.sp)
                            }
                        }
                    }
                }
                PropRow(
                    "Comments",
                ) { Text("${d.comments.size}${if (d.comments_has_more) "+" else ""}", color = NewTheme.TextPrimary, fontSize = 13.sp) }
            }
        }
        if (d.linked_sessions.isNotEmpty()) {
            item {
                Column(
                    Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(NewTheme.FieldRadius))
                        .background(NewTheme.Card)
                        .padding(12.dp),
                    verticalArrangement = Arrangement.spacedBy(4.dp),
                ) {
                    Text("Sessions", color = NewTheme.TextMuted, fontSize = 12.sp, fontWeight = FontWeight.SemiBold)
                    d.linked_sessions.forEach { session ->
                        Row(
                            Modifier.fillMaxWidth().clickable { onOpenSession(session.id) }.padding(vertical = 6.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Text(session.title, color = NewTheme.TextPrimary, fontSize = 13.sp, modifier = Modifier.weight(1f), maxLines = 1, overflow = TextOverflow.Ellipsis)
                            if (session.settled_at != null) TintPill("Settled", NewTheme.TextMuted)
                        }
                    }
                }
            }
        }
        if (d.checks.isNotEmpty()) {
            item {
                Column(Modifier.fillMaxWidth().clip(RoundedCornerShape(NewTheme.FieldRadius)).background(NewTheme.Card)) {
                    d.checks.forEachIndexed { i, c ->
                        val tint = checkTint(c)
                        Row(
                            Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 12.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Box(Modifier.size(9.dp).clip(CircleShape).background(tint))
                            Text(
                                c.name,
                                color = NewTheme.TextPrimary,
                                fontSize = 14.sp,
                                modifier = Modifier.weight(1f).padding(start = 12.dp),
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                            Text(c.conclusion.ifBlank { c.status }.replace('_', ' '), color = NewTheme.TextMuted, fontSize = 12.sp)
                        }
                        if (i != d.checks.lastIndex) {
                            Box(
                                Modifier
                                    .fillMaxWidth()
                                    .padding(start = 16.dp)
                                    .size(1.dp)
                                    .background(NewTheme.Divider),
                            )
                        }
                    }
                }
            }
        }
        item {
            Text("Description", color = NewTheme.TextSecondary, fontSize = 13.sp, fontWeight = FontWeight.SemiBold)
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
private fun PropRow(
    label: String,
    content: @Composable () -> Unit,
) {
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.Top) {
        Text(label, color = NewTheme.TextMuted, fontSize = 13.sp, modifier = Modifier.size(width = 84.dp, height = 20.dp))
        Box(Modifier.weight(1f)) { content() }
    }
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
private fun TimelineTab(d: PullRequestDetail) {
    val entries =
        remember(d) {
            (
                d.reviews
                    .filter { it.body.isNotBlank() || it.state != "COMMENTED" }
                    .map { Triple(it.author, "${reviewLabel(it.state)}", it.body to it.submitted_at) } +
                    d.comments.map { Triple(it.author, "commented", it.body to it.created_at) }
            ).sortedBy { it.third.second }
        }
    if (entries.isEmpty()) {
        EmptyView("No activity yet", description = "Reviews and comments show up here.", icon = TablerIcons.Outline.GitPullRequest)
        return
    }
    LazyColumn(
        modifier = Modifier.fillMaxSize(),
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

/** How many rows from the end of the files list the next page is requested. */
private const val FILES_PREFETCH_ROWS = 10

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
                description = state.error,
                icon = TablerIcons.Outline.GitPullRequest,
                iconTint = NewTheme.Danger,
            )
        }

        state.files.isEmpty() && (state.loading || !state.requested) -> {
            FilesSkeleton()
        }

        state.files.isEmpty() -> {
            EmptyView("No changed files", icon = TablerIcons.Outline.GitPullRequest)
        }

        else -> {
            LazyColumn(
                state = listState,
                modifier = Modifier.fillMaxSize(),
                contentPadding =
                    androidx.compose.foundation.layout
                        .PaddingValues(16.dp),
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

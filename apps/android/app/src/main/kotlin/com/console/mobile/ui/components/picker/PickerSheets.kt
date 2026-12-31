package com.console.mobile.ui.components.picker

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.Icon
import androidx.compose.material3.LoadingIndicator
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.console.mobile.AppContainer
import com.console.mobile.core.util.formatContextWindow
import com.console.mobile.core.util.formatModelName
import com.console.mobile.data.api.ApiException
import com.console.mobile.data.model.GithubRepo
import com.console.mobile.data.model.favoriteKey
import com.console.mobile.data.store.collectFor
import com.console.mobile.ui.components.common.new.ActionButton
import com.console.mobile.ui.components.common.new.ActionButtonKind
import com.console.mobile.ui.components.common.new.ActionRow
import com.console.mobile.ui.components.common.new.Banner
import com.console.mobile.ui.components.common.new.BaseSheet
import com.console.mobile.ui.components.common.new.IconTabPill
import com.console.mobile.ui.components.common.new.InlineEmptyState
import com.console.mobile.ui.components.common.new.LoadingState
import com.console.mobile.ui.components.common.new.Note
import com.console.mobile.ui.components.common.new.OptionRow
import com.console.mobile.ui.components.common.new.SearchInput
import com.console.mobile.ui.components.common.new.Section
import com.console.mobile.ui.components.common.new.SectionCard
import com.console.mobile.ui.components.common.new.SectionDivider
import com.console.mobile.ui.components.common.new.TabPill
import com.console.mobile.ui.components.common.new.TintPill
import com.console.mobile.ui.components.confirmAlert
import com.console.mobile.ui.theme.NewTheme
import console.v1.Model
import console.v1.ProjectInfo
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.filled.Star
import io.github.lyxnx.compose.ui.tablericons.outline.Brain
import io.github.lyxnx.compose.ui.tablericons.outline.BrandGithub
import io.github.lyxnx.compose.ui.tablericons.outline.GitBranch
import io.github.lyxnx.compose.ui.tablericons.outline.Refresh
import io.github.lyxnx.compose.ui.tablericons.outline.Star
import io.github.lyxnx.compose.ui.tablericons.outline.X
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch

/*
 * Selection sheets shared by the composer strip and settings. These are
 * generic "pick one of N" surfaces — no chat state, no session mutation — so
 * they live with the other shared UI rather than inside a feature.
 */

/**
 * Which server a new chat is created on. The server is the first choice: the
 * projects and branches offered after it are that server's.
 */
@Composable
fun ServerPickerSheet(
    servers: List<com.console.mobile.data.store.Environment>,
    selectedId: String?,
    onDismiss: () -> Unit,
    onSelect: (com.console.mobile.data.store.Environment) -> Unit,
) {
    BaseSheet(onDismiss = onDismiss, title = "Server") {
        SectionCard {
            servers.forEachIndexed { index, env ->
                OptionRow(
                    title = env.name,
                    subtitle =
                        com.console.mobile.core.util
                            .urlHostPort(env.url),
                    selected = env.id == selectedId,
                    leading = {
                        Icon(
                            com.console.mobile.ui.components.common.new.ServerIconVector,
                            contentDescription = null,
                            tint = NewTheme.TextSecondary,
                            modifier = Modifier.size(18.dp),
                        )
                    },
                ) { onSelect(env) }
                if (index < servers.lastIndex) SectionDivider()
            }
        }
    }
}

@Composable
fun ProjectPickerSheet(
    serverId: String?,
    projects: List<ProjectInfo>,
    selectedId: String?,
    locked: Boolean,
    onDismiss: () -> Unit,
    onSelect: (ProjectInfo) -> Unit,
    onSelectNone: () -> Unit = {},
    onAddProject: () -> Unit = {},
    onConnectGithub: () -> Unit = {},
    title: String = "Select Folder",
    /** Several projects can be ticked at once: [selectedIds] are ticked and the sheet stays open. */
    multiple: Boolean = false,
    selectedIds: Set<String> = emptySet(),
    /** Offers "No project" and adding or cloning one; off when the choice must be an existing project. */
    allowNone: Boolean = true,
) {
    BaseSheet(onDismiss = onDismiss, title = title) {
        if (locked) {
            Text(
                "Folder cannot be changed once a chat has started.",
                color = NewTheme.TextMuted,
                fontSize = 14.sp,
                modifier = Modifier.padding(horizontal = 4.dp, vertical = 8.dp),
            )
        } else {
            SectionCard {
                projects.forEachIndexed { index, p ->
                    OptionRow(
                        title = p.name,
                        subtitle = p.path,
                        selected = if (multiple) p.id in selectedIds else p.id == selectedId,
                        monoSubtitle = true,
                    ) { onSelect(p) }
                    if (index < projects.lastIndex || allowNone) SectionDivider()
                }
                if (allowNone) {
                    OptionRow(title = "No project", subtitle = "Work in a scratch folder", selected = selectedId == null) { onSelectNone() }
                }
            }
            if (allowNone) {
                ActionButton(
                    text = "Add new project",
                    onClick = onAddProject,
                    kind = if (projects.isEmpty()) ActionButtonKind.Primary else ActionButtonKind.Secondary,
                    modifier = Modifier.fillMaxWidth().padding(top = 20.dp),
                )
                GithubPickerSection(serverId = serverId, onSelect = onSelect, onConnectGithub = onConnectGithub)
            }
        }
    }
}

// Must match the server's picker page size.
private const val GITHUB_PAGE_SIZE = 30

/**
 * The GitHub part of a project picker: the connected account's repositories,
 * cloned on tap and then selected like any local project — the clone lands in
 * the server's projects root (~/console/projects), no folder picking here.
 * Mirrors the desktop's github_menu_section, so loading, retry and the
 * "Connect GitHub…" handoff behave the same on both.
 */
@Composable
private fun GithubPickerSection(
    serverId: String?,
    onSelect: (ProjectInfo) -> Unit,
    onConnectGithub: () -> Unit,
) {
    val scope = rememberCoroutineScope()
    var repos by remember { mutableStateOf<List<GithubRepo>?>(null) }
    var loading by remember { mutableStateOf(true) }
    // A real failure (network, server). Not-connected is a state, not an
    // error: it leaves this null and shows the connect handoff instead.
    var error by remember { mutableStateOf<String?>(null) }
    // The clone belongs to the repository, not this sheet: closing the sheet
    // leaves it running, and reopening shows how far it is.
    val clones by AppContainer.projectRepository.clones.collectAsStateWithLifecycle()
    val cloning = serverId?.let { clones[it] }
    var cloneError by remember { mutableStateOf<String?>(null) }

    var loadJob by remember { mutableStateOf<Job?>(null) }

    fun load() {
        loadJob?.cancel()
        loadJob =
            scope.launch {
                loading = true
                error = null
                try {
                    val target = serverId ?: error("No server is saved")
                    var all = emptyList<GithubRepo>()
                    var page = 1
                    do {
                        val batch = AppContainer.projectRepository.listGithubRepos(target, page++)
                        val before = all.size
                        all = (all + batch).distinctBy { it.fullName }
                        repos = all
                        loading = false
                        // A server that predates paging repeats the same list.
                    } while (batch.size == GITHUB_PAGE_SIZE && all.size > before)
                } catch (e: CancellationException) {
                    throw e
                } catch (e: ApiException) {
                    if (e.code != "409") error = e.message ?: "Couldn't load repositories"
                } catch (_: Exception) {
                    error = "Couldn't load repositories"
                } finally {
                    loading = false
                }
            }
    }
    LaunchedEffect(Unit) { load() }

    fun clone(repo: GithubRepo) {
        val target = serverId ?: return
        cloneError = null
        AppContainer.projectRepository.startClone(target, repo.fullName.ifBlank { repo.name }, repo.cloneUrl) { result ->
            result
                .onSuccess { if (scope.isActive) onSelect(it) }
                .onFailure {
                    val reason = it.message ?: "Clone failed"
                    if (scope.isActive) cloneError = reason else confirmAlert("Couldn't clone ${repo.name}", reason)
                }
        }
    }

    cloneError?.let {
        Banner(text = it, modifier = Modifier.padding(top = 12.dp))
    }
    Section(title = "GitHub") {
        when {
            loading -> {
                Note("Loading repositories…")
            }

            error != null && repos == null -> {
                Note("Couldn't load repositories")
                ActionRow(icon = TablerIcons.Outline.Refresh, title = "Retry") { load() }
            }

            repos == null -> {
                ActionRow(icon = TablerIcons.Outline.BrandGithub, title = "Connect GitHub…") { onConnectGithub() }
            }

            repos?.isEmpty() == true -> {
                InlineEmptyState(
                    title = "No repositories found",
                    description = "Nothing on this GitHub account matches.",
                    icon = TablerIcons.Outline.BrandGithub,
                )
            }

            else -> {
                repos?.forEach { repo ->
                    val label = repo.fullName.ifBlank { repo.name }
                    val busy = cloning?.label == label
                    val percent =
                        cloning
                            ?.progress
                            ?.percent
                            ?.let { " $it%" }
                            .orEmpty()
                    OptionRow(
                        title = if (busy) "Cloning $label…$percent" else label,
                        subtitle = repo.description ?: if (repo.private) "Private" else null,
                    ) {
                        if (cloning == null) clone(repo)
                    }
                    SectionDivider()
                }
                ActionRow(icon = TablerIcons.Outline.Refresh, title = "Refresh") { load() }
            }
        }
    }
}

/** A starred model, resolved far enough to render a row in the favourites tab. */
private data class FavoriteEntry(
    val provider: String,
    val model: Model,
    val providerLabel: String,
)

/** Provider → model browser, with the desktop's favourites tab and per-row star. */
@Composable
fun ModelPickerSheet(
    serverId: String?,
    title: String = "Select Model",
    selectedModel: String?,
    selectedProvider: String?,
    onDismiss: () -> Unit,
    onSelect: (String, String?) -> Unit,
    onClear: (() -> Unit)? = null,
    containerColor: Color = NewTheme.SurfaceContainerLow,
) {
    val providerState by AppContainer.providerStateHolder.slices.collectFor(serverId)
    val scope = rememberCoroutineScope()
    var search by remember { mutableStateOf("") }
    val providers = providerState.providers.filter { it.connected != false }
    val pageCount = 1 + providers.size
    val pagerState = rememberPagerState(initialPage = 0, pageCount = { pageCount })
    val tabListState = rememberLazyListState()
    val showFavorites = pagerState.currentPage == 0
    val activeProvider = if (pagerState.currentPage in 1..providers.size) providers[pagerState.currentPage - 1].name else null

    LaunchedEffect(serverId) {
        val id = serverId ?: return@LaunchedEffect
        // With every provider's models: favourite rows can live under any of them.
        AppContainer.providerRepository.loadProviders(id, withModels = true)
        AppContainer.providerRepository.loadFavorites(id)
    }
    // Keep the selected tab pill scrolled into view when swiping between pages.
    LaunchedEffect(pagerState.currentPage) {
        if (pagerState.currentPage < pageCount) {
            tabListState.animateScrollToItem(pagerState.currentPage)
        }
    }
    // Load the models for whichever provider tab is showing. Without this the
    // provider tabs never fetch anything — only the favourites tab does, which
    // is why it appeared to be the only one with a working loading state.
    LaunchedEffect(activeProvider) {
        val id = serverId
        if (id != null) activeProvider?.let { AppContainer.providerRepository.loadModels(id, it) }
    }

    val modelsByProvider = providerState.modelsByProvider
    val favorites = providerState.favorites
    val favoriteEntries: List<FavoriteEntry> =
        favorites.mapNotNull { key ->
            val sep = key.indexOf(':')
            if (sep <= 0) return@mapNotNull null
            val provider = key.substring(0, sep)
            val modelId = key.substring(sep + 1)
            val model = modelsByProvider[provider]?.firstOrNull { it.id == modelId } ?: return@mapNotNull null
            val entry = providers.firstOrNull { it.name == provider } ?: return@mapNotNull null
            FavoriteEntry(provider, model, entry.display_name.ifBlank { provider })
        }

    fun toggleFavorite(
        providerId: String,
        modelId: String,
    ) {
        val isFav = favoriteKey(providerId, modelId) in favorites
        val id = serverId ?: return
        scope.launch { AppContainer.providerRepository.setFavorite(id, providerId, modelId, !isFav) }
    }

    // The list scrolls itself (LazyColumn), so the sheet must not also scroll.
    BaseSheet(onDismiss = onDismiss, title = title, scrollable = false, containerColor = containerColor) {
        if (providers.isNotEmpty()) {
            LazyRow(
                state = tabListState,
                modifier = Modifier.fillMaxWidth().padding(bottom = 12.dp),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                // Favourites tab: a star ahead of the provider tabs, matching the desktop's tab bar.
                item {
                    IconTabPill(TablerIcons.Outline.Star, "Favorites", selected = showFavorites) {
                        scope.launch { pagerState.animateScrollToPage(0) }
                    }
                }
                itemsIndexed(providers, key = { _, p -> p.name }) { index, p ->
                    TabPill(
                        label = p.display_name.ifBlank { p.name },
                        selected = pagerState.currentPage == index + 1,
                    ) {
                        scope.launch { pagerState.animateScrollToPage(index + 1) }
                    }
                }
            }
        }
        SearchInput(
            value = search,
            onValueChange = { search = it },
            placeholder = "Search models…",
            modifier = Modifier.fillMaxWidth().padding(bottom = 12.dp),
        )
        if (onClear != null) {
            Column(
                modifier =
                    Modifier
                        .fillMaxWidth()
                        .padding(bottom = 12.dp)
                        .clip(RoundedCornerShape(NewTheme.CardRadius))
                        .background(NewTheme.Card),
            ) {
                OptionRow(
                    title = "Not set",
                    leading = {
                        Icon(
                            TablerIcons.Outline.X,
                            contentDescription = null,
                            tint = NewTheme.TextMuted,
                            modifier = Modifier.size(18.dp),
                        )
                    },
                ) {
                    onDismiss()
                    onClear()
                }
            }
        }
        val q = search.trim().lowercase()
        val activeLoading = activeProvider?.let { providerState.loadingModels[it] } == true || providerState.loadingProviders
        // The favourites tab resolves entries against every provider's model
        // list, so it has to wait on all of them — not just the favourites
        // request, which finishes long before the models arrive.
        val anyModelLoading =
            providerState.loadingProviders ||
                providerState.providers.any { providerState.loadingModels[it.name] == true }
        // On the first frame the provider list is still in flight, so no
        // per-provider flag is set yet. Without this the sheet flashes
        // "No models available" before the spinner ever appears.
        val bootstrapping = providerState.providers.isEmpty() && providerState.error == null

        // Star button for a row. Filled once starred, outline otherwise.
        @Composable
        fun starFor(
            providerId: String,
            modelId: String,
        ) {
            val isFav = favoriteKey(providerId, modelId) in favorites
            Icon(
                if (isFav) TablerIcons.Filled.Star else TablerIcons.Outline.Star,
                contentDescription = if (isFav) "Remove from favorites" else "Add to favorites",
                tint = if (isFav) NewTheme.Warning else NewTheme.TextMuted,
                modifier = Modifier.size(22.dp).clickable { toggleFavorite(providerId, modelId) },
            )
        }

        val pagerHeight = (LocalConfiguration.current.screenHeightDp * 0.52f).dp.coerceIn(320.dp, 520.dp)
        HorizontalPager(
            state = pagerState,
            modifier = Modifier.fillMaxWidth().height(pagerHeight),
            verticalAlignment = Alignment.Top,
        ) { page ->
            if (page == 0) {
                val visibleFavorites =
                    if (q.isEmpty()) {
                        favoriteEntries
                    } else {
                        favoriteEntries.filter {
                            it.model.id
                                .lowercase()
                                .contains(q)
                        }
                    }
                when {
                    (providerState.loadingFavorites || anyModelLoading || bootstrapping) && favoriteEntries.isEmpty() -> {
                        LoadingState()
                    }

                    providers.isEmpty() && providerState.providers.isNotEmpty() -> {
                        ModelPlaceholder("Connect a provider in Settings")
                    }

                    visibleFavorites.isEmpty() -> {
                        ModelPlaceholder(
                            if (search.isNotEmpty()) "No matching favorites" else "No favorites yet — tap a star to pin a model",
                        )
                    }

                    else -> {
                        ModelListCard(visibleFavorites, key = { favoriteKey(it.provider, it.model.id) }) { entry ->
                            val isSelected = entry.model.id == selectedModel && entry.provider == selectedProvider
                            OptionRow(
                                title = formatModelName(entry.model.id),
                                // Provider is not shown as a tab here, so it belongs on the row (desktop parity).
                                subtitle = "${entry.providerLabel} · ${formatContextWindow(entry.model.context_window)} context",
                                titleBadge =
                                    if (isSelected) {
                                        { TintPill("Active", NewTheme.Accent, horizontalPadding = 12.dp, verticalPadding = 3.dp) }
                                    } else {
                                        null
                                    },
                                trailing = { starFor(entry.provider, entry.model.id) },
                            ) { onSelect(entry.model.id, entry.provider) }
                        }
                    }
                }
            } else {
                val pageProvider = providers.getOrNull(page - 1)?.name
                val models: List<Model> = pageProvider?.let { providerState.modelsByProvider[it] } ?: emptyList()
                val pageLoading = pageProvider?.let { providerState.loadingModels[it] } == true || providerState.loadingProviders
                val filtered = if (q.isEmpty()) models else models.filter { it.id.lowercase().contains(q) }
                when {
                    (pageLoading || bootstrapping) && models.isEmpty() -> {
                        LoadingState()
                    }

                    filtered.isEmpty() -> {
                        ModelPlaceholder(if (search.isNotEmpty()) "No matching models found" else "No models available")
                    }

                    else -> {
                        ModelListCard(filtered.take(100), key = { it.id }) { m ->
                            val providerId = pageProvider.orEmpty()
                            val isSelected = m.id == selectedModel
                            OptionRow(
                                title = formatModelName(m.id),
                                // The formatted name is already the row title, so the id under it
                                // repeated itself — the context window is the useful second line.
                                subtitle = "${formatContextWindow(m.context_window)} context",
                                titleBadge =
                                    if (isSelected) {
                                        { TintPill("Active", NewTheme.Accent, horizontalPadding = 12.dp, verticalPadding = 3.dp) }
                                    } else {
                                        null
                                    },
                                trailing = { starFor(providerId, m.id) },
                            ) { onSelect(m.id, pageProvider) }
                        }
                    }
                }
            }
        }
    }
}

/**
 * The model rows in one rounded card. The list owns the remaining sheet height
 * and scrolls within it: a plain Column here grew past the sheet on long
 * provider lists (antigravity) with no way to reach the overflow items.
 */
@Composable
private fun <T> ModelListCard(
    items: List<T>,
    key: (T) -> Any,
    row: @Composable (T) -> Unit,
) {
    LazyColumn(
        modifier =
            Modifier
                .fillMaxWidth()
                .clip(RoundedCornerShape(NewTheme.CardRadius))
                .background(NewTheme.Card),
    ) {
        itemsIndexed(items, key = { _, item -> key(item) }) { index, item ->
            row(item)
            if (index < items.lastIndex) SectionDivider()
        }
    }
}

@Composable
private fun ModelPlaceholder(message: String) {
    Box(modifier = Modifier.fillMaxWidth().padding(vertical = 32.dp), contentAlignment = Alignment.Center) {
        Text(message, color = NewTheme.TextSecondary, fontSize = 14.sp)
    }
}

/**
 * Thinking-level picker for the composer's brain button. One row per level
 * the model declares, each with a brain glyph in desktop's per-level color.
 */
@Composable
fun ThinkingLevelPickerSheet(
    levels: List<String>,
    current: String,
    onDismiss: () -> Unit,
    onSelect: (String) -> Unit,
) {
    BaseSheet(onDismiss = onDismiss, title = "Thinking Level") {
        SectionCard {
            levels.forEachIndexed { index, level ->
                OptionRow(
                    title = level.replaceFirstChar { it.uppercase() },
                    selected = level == current,
                    leading = {
                        Icon(
                            TablerIcons.Outline.Brain,
                            contentDescription = null,
                            tint = NewTheme.TextSecondary,
                            modifier = Modifier.size(18.dp),
                        )
                    },
                ) { onSelect(level) }
                if (index < levels.lastIndex) SectionDivider()
            }
        }
    }
}

/**
 * Branch picker for a chat's project. "New worktree" is an action, not a
 * selection, so it sits in its own card above the branch list.
 *
 * [locked] covers a run in flight and a chat that already has messages: a
 * branch switch mid-stream would only land on the next turn, and a worktree
 * can only be attached to a message-less session.
 */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
fun BranchPickerSheet(
    branches: List<console.v1.GitBranchInfo>?,
    loading: Boolean,
    locked: Boolean,
    lockedReason: String?,
    worktreeBranch: String?,
    canStartWorktree: Boolean,
    /** Branch a switch is in flight to; rows are inert and this one shows progress. */
    switchingTo: String? = null,
    /** Why the last switch was refused, shown above the list. */
    error: String? = null,
    onDismiss: () -> Unit,
    onSelect: (String) -> Unit,
    onNewWorktree: () -> Unit,
    title: String = "Branch",
    /** Highlights this branch instead of the checked-out one. */
    selectedName: String? = null,
    /** Optional first row that clears the choice, e.g. "Use default branch". */
    onUseDefault: (() -> Unit)? = null,
) {
    // The branch list scrolls itself, so the sheet must not also scroll.
    BaseSheet(onDismiss = onDismiss, title = title, scrollable = false) {
        if (locked && !lockedReason.isNullOrBlank()) {
            Text(
                lockedReason,
                color = NewTheme.TextMuted,
                fontSize = 14.sp,
                modifier = Modifier.padding(horizontal = 4.dp, vertical = 4.dp),
            )
        }
        if (!error.isNullOrBlank()) {
            Banner(error, modifier = Modifier.padding(vertical = 8.dp))
        }
        Column(modifier = Modifier.alpha(if (locked) 0.45f else 1f)) {
            if (onUseDefault != null) {
                SectionCard(modifier = Modifier.padding(bottom = 12.dp)) {
                    OptionRow(
                        title = "Use default branch",
                        subtitle = "Let the repository's default branch be the starting point",
                        selected = selectedName == "",
                    ) { onUseDefault() }
                }
            }
            if (worktreeBranch == null && canStartWorktree) {
                SectionCard(modifier = Modifier.padding(bottom = 12.dp)) {
                    OptionRow(title = "New worktree", subtitle = "Work in an isolated copy on its own branch") {
                        if (!locked) onNewWorktree()
                    }
                }
            }
            when {
                loading && branches == null -> {
                    LoadingState()
                }

                branches.isNullOrEmpty() -> {
                    InlineEmptyState(
                        title = "No branches found",
                        description = "This repository has no branches to switch to.",
                        icon = TablerIcons.Outline.GitBranch,
                    )
                }

                else -> {
                    LazyColumn(
                        modifier =
                            Modifier
                                .fillMaxWidth()
                                .weight(1f, fill = false)
                                .clip(RoundedCornerShape(NewTheme.CardRadius))
                                .background(NewTheme.Card),
                    ) {
                        itemsIndexed(branches, key = { _, b -> b.name }) { index, b ->
                            OptionRow(
                                title = b.name,
                                selected = if (selectedName != null) b.name == selectedName else b.current,
                                trailing =
                                    if (switchingTo == b.name) {
                                        { LoadingIndicator(color = NewTheme.TextMuted, modifier = Modifier.size(20.dp)) }
                                    } else {
                                        null
                                    },
                            ) { if (!locked && switchingTo == null) onSelect(b.name) }
                            if (index < branches.lastIndex) SectionDivider()
                        }
                    }
                }
            }
        }
    }
}

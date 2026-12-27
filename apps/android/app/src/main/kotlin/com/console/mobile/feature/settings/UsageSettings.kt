package com.console.mobile.feature.settings

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.PrimaryTabRow
import androidx.compose.material3.Tab
import androidx.compose.material3.Text
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.console.mobile.AppContainer
import com.console.mobile.core.util.formatUsageValue
import com.console.mobile.core.util.limitTone
import com.console.mobile.core.util.usageResetLabel
import com.console.mobile.core.util.usedPercent
import com.console.mobile.data.store.collectFor
import com.console.mobile.ui.components.ProviderIcon
import com.console.mobile.ui.components.common.new.HeaderIconButton
import com.console.mobile.ui.components.common.new.InlineEmptyState
import com.console.mobile.ui.components.common.new.MeterBar
import com.console.mobile.ui.components.common.new.Note
import com.console.mobile.ui.components.common.new.PageBottomPadding
import com.console.mobile.ui.components.common.new.PageHeader
import com.console.mobile.ui.components.common.new.PageHeaderHeight
import com.console.mobile.ui.components.common.new.ProvideHazeState
import com.console.mobile.ui.components.common.new.Section
import com.console.mobile.ui.components.common.new.SectionDivider
import com.console.mobile.ui.components.common.new.SectionSkeleton
import com.console.mobile.ui.components.common.new.SkeletonLoader
import com.console.mobile.ui.components.picker.ServerPickerSheet
import com.console.mobile.ui.theme.NewTheme
import com.console.mobile.ui.theme.color
import console.v1.UsageLimit
import console.v1.UsageReport
import dev.chrisbanes.haze.hazeSource
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.Adjustments
import io.github.lyxnx.compose.ui.tablericons.outline.AlertTriangle
import io.github.lyxnx.compose.ui.tablericons.outline.ChartBar
import kotlinx.coroutines.launch

/**
 * Port of screens/settings/usage-settings.tsx + usage-provider-card + usage-limit-row.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun UsageSettings(onBack: (() -> Unit)? = null) {
    val envState by AppContainer.environmentsStateHolder.state.collectAsStateWithLifecycle()
    val serverId =
        com.console.mobile.data.store
            .settingsServerId(AppContainer.settingsSelection, envState)
    val usageState by AppContainer.usageStateHolder.slices.collectFor(serverId)
    val authState by AppContainer.authStateHolder.slices.collectFor(serverId)
    var serverPickerOpen by remember { mutableStateOf(false) }
    val pagerState = rememberPagerState(pageCount = { 2 })
    val pagerScope = rememberCoroutineScope()
    val showStats = pagerState.currentPage == 1
    val shownEnv = envState.environments.firstOrNull { it.id == serverId }

    LaunchedEffect(serverId) {
        val id = serverId ?: return@LaunchedEffect
        AppContainer.authRepository.loadStatus(id)
        // A key provider's card reads "connected" from whether a key is
        // stored, so the credential status has to be loaded too.
        AppContainer.authRepository.loadProviderCredentials(id)
        AppContainer.usageRepository.loadAllUsage(id)
    }
    LaunchedEffect(serverId, showStats) {
        val id = serverId ?: return@LaunchedEffect
        if (showStats) AppContainer.usageRepository.loadStats(id, usageState.statsDays)
    }

    val cards =
        listOf(
            UsageCard(
                "antigravity",
                "Google Antigravity",
                connected = authState.status?.get("antigravity")?.logged_in == true,
                email = authState.status?.get("antigravity")?.email,
            ),
            UsageCard(
                "codex",
                "OpenAI Codex",
                connected = authState.status?.get("codex")?.logged_in == true,
                email = authState.status?.get("codex")?.email,
            ),
            UsageCard(
                "claude",
                "Anthropic Claude",
                connected = authState.status?.get("claude")?.logged_in == true,
                email = authState.status?.get("claude")?.email,
            ),
            // OpenCode Go authenticates with a pasted key, not an OAuth session,
            // so its card is driven by the credential status instead.
            UsageCard(
                "opencode",
                "OpenCode Go",
                connected = authState.providerCredentials["opencode"]?.configured == true,
                email = null,
                usesApiKey = true,
            ),
        )
    val isLoading = usageState.loading && usageState.reports.isEmpty()

    ProvideHazeState { hazeState ->
        Box(modifier = Modifier.fillMaxSize().background(NewTheme.Background)) {
            SkeletonLoader(
                loading = isLoading,
                modifier = Modifier.fillMaxSize().hazeSource(state = hazeState),
                skeleton = {
                    Column(modifier = Modifier.fillMaxSize().padding(horizontal = 16.dp).padding(top = PageHeaderHeight)) {
                        SectionSkeleton(rows = 2)
                        SectionSkeleton(rows = 2)
                        SectionSkeleton(rows = 2)
                    }
                },
            ) {
                PullToRefreshBox(
                    isRefreshing = usageState.loading && usageState.reports.isNotEmpty(),
                    onRefresh = {
                        serverId?.let {
                            if (showStats) {
                                AppContainer.usageRepository.loadStats(it, usageState.statsDays)
                            } else {
                                AppContainer.usageRepository.loadAllUsage(it, force = true)
                            }
                        }
                    },
                    modifier = Modifier.fillMaxSize(),
                ) {
                    Column(modifier = Modifier.fillMaxSize().padding(top = PageHeaderHeight)) {
                        PrimaryTabRow(
                            selectedTabIndex = pagerState.currentPage,
                            containerColor = Color.Transparent,
                            contentColor = NewTheme.Accent,
                            modifier = Modifier.fillMaxWidth().padding(top = 8.dp),
                        ) {
                            listOf("Limits", "Usage").forEachIndexed { i, title ->
                                Tab(
                                    selected = pagerState.currentPage == i,
                                    onClick = { pagerScope.launch { pagerState.animateScrollToPage(i) } },
                                    text = { Text(title, style = MaterialTheme.typography.titleSmall) },
                                    selectedContentColor = NewTheme.Accent,
                                    unselectedContentColor = NewTheme.TextSecondary,
                                )
                            }
                        }
                        HorizontalPager(state = pagerState, modifier = Modifier.fillMaxSize()) { page ->
                            Column(
                                modifier =
                                    Modifier
                                        .fillMaxSize()
                                        .verticalScroll(rememberScrollState())
                                        .padding(horizontal = 16.dp)
                                        .padding(bottom = PageBottomPadding),
                            ) {
                                if (page == 1) {
                                    UsageStatsContent(
                                        stats = usageState.stats,
                                        loading = usageState.statsLoading,
                                        error = usageState.statsError,
                                        days = usageState.statsDays,
                                        onDays = { d -> serverId?.let { AppContainer.usageRepository.loadStats(it, d) } },
                                    )
                                } else {
                                    Text(
                                        "Remaining quota for your signed-in providers. Pull to refresh.",
                                        color = NewTheme.TextSecondary,
                                        fontSize = 14.sp,
                                        modifier = Modifier.padding(horizontal = 12.dp).padding(top = 8.dp),
                                    )
                                    cards.forEach { card ->
                                        UsageProviderCard(
                                            provider = card.providerId,
                                            displayName = card.displayName,
                                            report = usageState.reports[card.providerId],
                                            connected = card.connected,
                                            email = card.email,
                                            usesApiKey = card.usesApiKey,
                                        )
                                    }
                                }
                            }
                        }
                    }
                }
            }
            PageHeader(
                title = "Usage",
                subtitle = shownEnv?.name,
                blurred = true,
                onBack = onBack,
                actions = {
                    if (envState.environments.size > 1) {
                        HeaderIconButton(
                            icon = TablerIcons.Outline.Adjustments,
                            contentDescription = "Switch server",
                            onClick = { serverPickerOpen = true },
                        )
                    }
                },
                modifier = Modifier.align(Alignment.TopCenter),
            )
        }
    }

    if (serverPickerOpen) {
        ServerPickerSheet(
            servers = envState.environments,
            selectedId = serverId,
            onDismiss = { serverPickerOpen = false },
            onSelect = { env ->
                AppContainer.settingsSelection.select(env.id)
                serverPickerOpen = false
            },
        )
    }
}

/**
 * One provider row on the usage screen. `usesApiKey` marks a provider whose
 * credential is a pasted key rather than an OAuth session: it has no account
 * email and is not "signed in", so the wording differs.
 */
private data class UsageCard(
    val providerId: String,
    val displayName: String,
    val connected: Boolean,
    val email: String?,
    val usesApiKey: Boolean = false,
)

@Composable
private fun UsageProviderCard(
    provider: String,
    displayName: String,
    report: UsageReport?,
    connected: Boolean,
    email: String?,
    usesApiKey: Boolean = false,
) {
    val mostPressured = report?.limits?.firstOrNull()
    val pressure = mostPressured?.let { usedPercent(it) }
    // Heading is the provider; the card holds its limits (or why there are none).
    Section(displayName) {
        Row(
            modifier = Modifier.fillMaxWidth().padding(horizontal = 18.dp, vertical = 14.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            ProviderIcon(provider = provider, sizeDp = 24)
            Column(modifier = Modifier.weight(1f).padding(start = 16.dp)) {
                val statusText =
                    if (usesApiKey) {
                        if (connected) "Using your API key" else "No API key set"
                    } else {
                        if (connected) (email ?: "Connected") else "Not connected"
                    }
                Text(
                    statusText,
                    color = if (connected) NewTheme.TextPrimary else NewTheme.TextMuted,
                    fontSize = 15.sp,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            if (mostPressured != null && pressure != null) {
                Text(
                    "${pressure.toInt()}%",
                    color = limitTone(mostPressured, pressure).color(),
                    fontSize = 15.sp,
                    fontWeight = FontWeight.SemiBold,
                )
            }
        }
        when {
            !connected -> {
                SectionDivider()
                Note(if (usesApiKey) "Add an API key under Providers to see quota." else "Sign in under Providers to see quota.")
            }

            report == null -> {
                SectionDivider()
                Row(
                    modifier = Modifier.fillMaxWidth().padding(horizontal = 18.dp, vertical = 16.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Icon(
                        TablerIcons.Outline.AlertTriangle,
                        contentDescription = null,
                        tint = NewTheme.Warning,
                        modifier = Modifier.size(18.dp),
                    )
                    Text(
                        if (usesApiKey) {
                            "Quota unavailable — the key may be invalid or the subscription inactive. Check it under Providers."
                        } else {
                            "Quota unavailable — token expired, project missing, or billing disabled. Re-login under Providers."
                        },
                        color = NewTheme.TextSecondary,
                        fontSize = 13.sp,
                        modifier = Modifier.padding(start = 12.dp),
                    )
                }
            }

            report.limits.isEmpty() -> {
                SectionDivider()
                InlineEmptyState(
                    title = "No limits reported",
                    description = "This provider does not publish any.",
                    icon = TablerIcons.Outline.ChartBar,
                )
            }

            else -> {
                report.limits.forEach { limit ->
                    SectionDivider()
                    UsageLimitRow(limit)
                }
            }
        }
    }
}

@Composable
private fun UsageLimitRow(limit: UsageLimit) {
    val percent = usedPercent(limit)
    val tone = limitTone(limit, percent).color()
    val reset = usageResetLabel(limit)
    val scope =
        listOfNotNull(
            limit.scope?.tier?.takeIf { it.isNotBlank() },
            limit.scope?.model_id?.takeIf { it.isNotBlank() },
        ).joinToString(" · ")
    Column(modifier = Modifier.fillMaxWidth().padding(horizontal = 18.dp, vertical = 14.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(
                limit.label,
                color = NewTheme.TextPrimary,
                fontSize = 15.sp,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f).padding(end = 8.dp),
            )
            Text(formatUsageValue(limit, percent), color = tone, fontSize = 14.sp, fontWeight = FontWeight.SemiBold)
        }
        val sub = listOfNotNull(scope.ifEmpty { null }, reset).joinToString(" · ")
        if (sub.isNotEmpty()) {
            Text(
                sub,
                color = NewTheme.TextMuted,
                fontSize = 12.sp,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.padding(top = 2.dp),
            )
        }
        MeterBar(percent, tone, modifier = Modifier.padding(top = 8.dp), height = 5.dp)
    }
}

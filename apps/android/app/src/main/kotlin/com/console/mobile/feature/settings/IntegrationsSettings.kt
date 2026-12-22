package com.console.mobile.feature.settings

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.console.mobile.AppContainer
import com.console.mobile.data.store.collectFor
import com.console.mobile.ui.components.common.new.ActionButton
import com.console.mobile.ui.components.common.new.ActionButtonKind
import com.console.mobile.ui.components.common.new.Banner
import com.console.mobile.ui.components.common.new.InlineEmptyState
import com.console.mobile.ui.components.common.new.LoadingState
import com.console.mobile.ui.components.common.new.Note
import com.console.mobile.ui.components.common.new.PageBottomPadding
import com.console.mobile.ui.components.common.new.PageHeader
import com.console.mobile.ui.components.common.new.PageHeaderHeight
import com.console.mobile.ui.components.common.new.ProvideHazeState
import com.console.mobile.ui.components.common.new.Section
import com.console.mobile.ui.components.common.new.SectionDivider
import com.console.mobile.ui.components.common.new.SectionSkeleton
import com.console.mobile.ui.components.common.new.SkeletonLoader
import com.console.mobile.ui.components.common.new.TonalIconButton
import com.console.mobile.ui.theme.NewTheme
import console.v1.IntegrationStatus
import dev.chrisbanes.haze.hazeSource
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.Puzzle
import io.github.lyxnx.compose.ui.tablericons.outline.Refresh

/**
 * Helper tools the server shells out to (gh CLI, the Linux desktop stack).
 * The Install button runs the official setup on the server; status is
 * detected live on every load.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun IntegrationsSettings(onBack: () -> Unit) {
    val envState by AppContainer.environmentsStateHolder.state.collectAsStateWithLifecycle()
    val serverId =
        com.console.mobile.data.store
            .settingsServerId(AppContainer.settingsSelection, envState)
    val integrationsState by AppContainer.integrationsStateHolder.slices.collectFor(serverId)

    LaunchedEffect(serverId) { serverId?.let { AppContainer.integrationsRepository.loadIntegrations(it) } }

    val isLoading = !integrationsState.loaded && integrationsState.integrations.isEmpty() && integrationsState.error == null

    ProvideHazeState { hazeState ->
        Box(modifier = Modifier.fillMaxSize().background(NewTheme.Background)) {
            Box(modifier = Modifier.fillMaxSize().hazeSource(state = hazeState)) {
                PullToRefreshBox(
                    isRefreshing = integrationsState.loading && integrationsState.integrations.isNotEmpty(),
                    onRefresh = {
                        serverId?.let { AppContainer.integrationsRepository.loadIntegrations(it) }
                    },
                    modifier = Modifier.fillMaxSize(),
                ) {
                    Column(
                        modifier =
                            Modifier
                                .fillMaxSize()
                                .verticalScroll(
                                    rememberScrollState(),
                                ).padding(horizontal = 16.dp)
                                .padding(top = PageHeaderHeight, bottom = PageBottomPadding),
                    ) {
                        Text(
                            "Helper tools the server uses on your behalf. Status is checked live on the server — install anything missing and the row updates when it finishes.",
                            color = NewTheme.TextSecondary,
                            fontSize = 14.sp,
                            modifier = Modifier.padding(horizontal = 12.dp).padding(top = 8.dp),
                        )
                        integrationsState.error?.let { Banner(it, modifier = Modifier.padding(horizontal = 16.dp).padding(top = 12.dp)) }
                        if (isLoading) {
                            LoadingState()
                        } else if (integrationsState.integrations.isEmpty()) {
                            InlineEmptyState(
                                title = "No integrations",
                                description = "This server reported no helper tools.",
                                icon = TablerIcons.Outline.Puzzle,
                            )
                        }
                        integrationsState.integrations.forEach { IntegrationCard(serverId, it, integrationsState.loading) }
                    }
                }
            }
            PageHeader(
                title = "Integrations",
                blurred = true,
                onBack = onBack,
                modifier = Modifier.align(Alignment.TopCenter),
            )
        }
    }
}

@Composable
private fun IntegrationCard(
    serverId: String?,
    row: IntegrationStatus,
    busy: Boolean,
) {
    // `installed` has explicit presence on the wire: absent reads as not
    // installed, matching the GitHub `connected` idiom.
    val installed = row.installed == true
    val updateAvailable = row.update_available == true
    Section(row.name) {
        Row(
            modifier = Modifier.fillMaxWidth().padding(horizontal = 18.dp, vertical = 14.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Column(modifier = Modifier.weight(1f).padding(end = 12.dp)) {
                Text(
                    if (!installed) {
                        "Not installed"
                    } else if (updateAvailable) {
                        "Update available"
                    } else {
                        "Installed"
                    },
                    color =
                        if (!installed) {
                            NewTheme.TextMuted
                        } else if (updateAvailable) {
                            NewTheme.Warning
                        } else {
                            NewTheme.Success
                        },
                    fontSize = 15.sp,
                    fontWeight = FontWeight.SemiBold,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Text(row.description, color = NewTheme.TextSecondary, fontSize = 13.sp, modifier = Modifier.padding(top = 2.dp))
                // Version and path are optional on the wire: a binary that
                // resolves but whose probe fails still reads installed, just
                // without details. The latest version joins the same line
                // when the server knows a newer one exists.
                val details =
                    listOfNotNull(
                        row.version?.takeIf { it.isNotBlank() }?.let { "v$it" },
                        row.latest_version?.takeIf { updateAvailable && it.isNotBlank() }?.let { "v$it available" },
                        row.binary_path?.takeIf { it.isNotBlank() },
                    ).joinToString(" · ")
                if (installed && details.isNotEmpty()) {
                    Text(
                        details,
                        color = NewTheme.TextMuted,
                        fontSize = 12.sp,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.padding(top = 2.dp),
                    )
                }
            }
        }
        if (!installed) {
            SectionDivider()
            Note("Install with: ${row.install_hint}")
            Text(
                row.install_url,
                color = NewTheme.TextMuted,
                fontSize = 12.sp,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.fillMaxWidth().padding(horizontal = 18.dp),
            )
            ActionButton(
                text = "Install",
                onClick = { serverId?.let { AppContainer.integrationsRepository.installIntegration(it, row.id) } },
                kind = ActionButtonKind.Primary,
                loading = busy,
                compact = true,
                modifier = Modifier.fillMaxWidth().padding(horizontal = 18.dp).padding(top = 12.dp, bottom = 16.dp),
            )
        } else if (updateAvailable) {
            SectionDivider()
            ActionButton(
                text = "Update",
                onClick = { serverId?.let { AppContainer.integrationsRepository.updateIntegration(it, row.id) } },
                kind = ActionButtonKind.Primary,
                loading = busy,
                compact = true,
                modifier = Modifier.fillMaxWidth().padding(horizontal = 18.dp).padding(top = 12.dp, bottom = 16.dp),
            )
        }
    }
}

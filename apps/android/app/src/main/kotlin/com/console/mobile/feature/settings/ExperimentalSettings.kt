package com.console.mobile.feature.settings

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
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
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.console.mobile.AppContainer
import com.console.mobile.data.api.ExperimentalFeature
import com.console.mobile.data.store.PILOT_FEATURE_ID
import com.console.mobile.data.store.PilotAvailability
import com.console.mobile.data.store.settingsServerId
import com.console.mobile.ui.components.common.new.Banner
import com.console.mobile.ui.components.common.new.EmptyView
import com.console.mobile.ui.components.common.new.LoadingState
import com.console.mobile.ui.components.common.new.PageBottomPadding
import com.console.mobile.ui.components.common.new.PageHeader
import com.console.mobile.ui.components.common.new.PageHeaderHeight
import com.console.mobile.ui.components.common.new.ProvideHazeState
import com.console.mobile.ui.components.common.new.SectionCard
import com.console.mobile.ui.components.common.new.PendingToggle
import com.console.mobile.ui.components.common.new.SectionDivider
import com.console.mobile.ui.components.common.new.ToggleSwitch
import com.console.mobile.ui.theme.NewTheme
import dev.chrisbanes.haze.hazeSource
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.Check
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

/** One server's features as last read. Outlives the page, so a change still running when it closes is not lost. */
private class ExperimentalFeatures(
    private val serverId: String,
) {
    /** Null when the last request left them unclear, or the server is too old to list them. */
    var features by mutableStateOf<List<ExperimentalFeature>?>(null)
    var outdated by mutableStateOf(false)
    var loading by mutableStateOf(false)
    var error by mutableStateOf<String?>(null)

    /** The one toggle change still running, and any tapped while it ran. */
    val toggles = PendingToggle()
    private var revision = 0

    /** Reads the features, or turns the one called [id] on or off first. */
    fun request(
        id: String? = null,
        enabled: Boolean = false,
    ) {
        if (id != null && toggles.pendingId != null) {
            toggles.begin(id, enabled)
            // Show the flip at once; its own request re-applies it when it starts.
            features = features?.map { if (it.id == id) it.copy(enabled = enabled) else it }
            return
        }
        if (id == null && toggles.pendingId != null) return
        toggles.clear()
        if (id != null) toggles.begin(id, enabled)
        val api = AppContainer.settingsServers.api(serverId)
        if (api == null) {
            loading = false
            error = "That server is no longer saved."
            return
        }
        val asked = ++revision
        loading = true
        error = null
        // Flip the tapped row now; the answer below replaces the list, or a failed read reverts it.
        if (id != null) {
            features = features?.map { if (it.id == id) it.copy(enabled = enabled) else it }
        }
        AppContainer.actionScope.launch {
            var failed: String? = null

            suspend fun attempt(send: suspend () -> List<ExperimentalFeature>?): Result<List<ExperimentalFeature>?> =
                try {
                    Result.success(send())
                } catch (e: CancellationException) {
                    throw e
                } catch (e: Exception) {
                    if (failed == null) failed = e.message ?: "Could not reach the server."
                    Result.failure(e)
                }

            var answer = attempt { if (id == null) api.experimentalFeatures() else api.setExperimentalFeature(id, enabled) }
            // A failed change may have been saved even so: ask.
            if (id != null && answer.isFailure) answer = attempt { api.experimentalFeatures() }
            if (asked != revision) return@launch
            features = answer.getOrNull()
            publishPilot()
            outdated = answer.isSuccess && features == null
            // Saved after all, so there is nothing to report.
            error = failed.takeUnless { features.orEmpty().any { it.id == id && it.enabled == enabled } }
            loading = false
            // A toggle tapped while this one ran goes next.
            toggles.finish()?.let { (nextId, nextEnabled) -> startChange(nextId, nextEnabled) } ?: toggles.clear()
        }
    }

    private fun publishPilot() {
        features?.firstOrNull { it.id == PILOT_FEATURE_ID }?.let { PilotAvailability.set(serverId, it.enabled) }
    }

    /** Start a queued toggle change; its row already shows the flipped value. */
    private fun startChange(
        id: String,
        enabled: Boolean,
    ) {
        val api = AppContainer.settingsServers.api(serverId)
        if (api == null) {
            loading = false
            toggles.clear()
            error = "That server is no longer saved."
            return
        }
        val asked = ++revision
        loading = true
        error = null
        AppContainer.actionScope.launch {
            var failed: String? = null

            suspend fun attempt(send: suspend () -> List<ExperimentalFeature>?): Result<List<ExperimentalFeature>?> =
                try {
                    Result.success(send())
                } catch (e: CancellationException) {
                    throw e
                } catch (e: Exception) {
                    if (failed == null) failed = e.message ?: "Could not reach the server."
                    Result.failure(e)
                }

            var answer = attempt { api.setExperimentalFeature(id, enabled) }
            if (answer.isFailure) answer = attempt { api.experimentalFeatures() }
            if (asked != revision) return@launch
            features = answer.getOrNull()
            publishPilot()
            outdated = answer.isSuccess && features == null
            error = failed.takeUnless { features.orEmpty().any { it.id == id && it.enabled == enabled } }
            loading = false
            toggles.finish()?.let { (nextId, nextEnabled) -> startChange(nextId, nextEnabled) } ?: toggles.clear()
        }
    }
}


private val featuresByServer = mutableMapOf<String, ExperimentalFeatures>()

@Composable
fun ExperimentalSettings(onBack: () -> Unit) {
    val envState by AppContainer.environmentsStateHolder.state.collectAsStateWithLifecycle()
    val serverId = settingsServerId(AppContainer.settingsSelection, envState)
    val state = serverId?.let { featuresByServer.getOrPut(it) { ExperimentalFeatures(it) } }

    LaunchedEffect(serverId) { state?.request() }

    Column(modifier = Modifier.fillMaxSize().background(NewTheme.Background)) {
        ProvideHazeState { hazeState ->
            Box(modifier = Modifier.fillMaxSize()) {
                Column(
                    modifier =
                        Modifier
                            .fillMaxSize()
                            .hazeSource(state = hazeState)
                            .verticalScroll(rememberScrollState())
                            .padding(horizontal = 16.dp)
                            .padding(top = PageHeaderHeight, bottom = PageBottomPadding),
                ) {
                    Text(
                        "Features still being tried out. Changes apply to this server right away.",
                        color = NewTheme.TextSecondary,
                        fontSize = 14.sp,
                        modifier = Modifier.padding(horizontal = 12.dp).padding(top = 8.dp),
                    )
                    var showSaved by remember { mutableStateOf(AppContainer.preferencesStore.showSavedCopies) }
                    Text(
                        "This device",
                        color = NewTheme.TextSecondary,
                        fontSize = 13.sp,
                        modifier = Modifier.padding(horizontal = 12.dp).padding(top = 16.dp),
                    )
                    SectionCard {
                        FeatureRow(
                            feature =
                                ExperimentalFeature(
                                    id = "showSavedCopies",
                                    name = "Keep copies of chats on this device",
                                    description = "Keeps the chat lists and opened chats on this device so they show instantly and only changes download. While off nothing is kept between launches, and reopening a chat this session still downloads only what changed.",
                                    enabled = showSaved,
                                ),
                            pending = false,
                            onEnabled = {
                                AppContainer.preferencesStore.showSavedCopies = it
                                showSaved = it
                                if (!it) AppContainer.savedCopies.clearCopies()
                            },
                        )
                    }
                    state?.error?.let { Banner(it, modifier = Modifier.padding(top = 16.dp)) }
                    val features = state?.features
                    if (features != null) {
                        SectionCard {
                            features.forEachIndexed { index, feature ->
                                FeatureRow(
                                    feature = feature,
                                    pending = state.toggles.isPending(feature.id),
                                    onEnabled = { state.request(feature.id, it) },
                                )
                                if (index < features.lastIndex) SectionDivider()
                            }
                        }
                    } else if (state?.loading == true) {
                        LoadingState("Loading features…")
                    } else if (state?.outdated == true) {
                        EmptyView(title = "Update this server to use experimental features")
                    } else if (state == null) {
                        EmptyView(title = "Add a server to use experimental features")
                    }
                }
                PageHeader(
                    title = "Experimental",
                    blurred = true,
                    onBack = onBack,
                    modifier = Modifier.align(Alignment.TopCenter),
                )
            }
        }
    }
}

@Composable
private fun FeatureRow(
    feature: ExperimentalFeature,
    pending: Boolean,
    onEnabled: (Boolean) -> Unit,
) {
    Row(
        modifier = Modifier.fillMaxWidth().padding(14.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Column(modifier = Modifier.weight(1f).alpha(if (pending) 0.5f else 1f)) {
            Text(feature.name, color = NewTheme.TextPrimary, fontSize = 15.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(
                feature.description,
                color = NewTheme.TextSecondary,
                fontSize = 12.sp,
                modifier = Modifier.padding(top = 2.dp),
            )
        }
        ToggleSwitch(checked = feature.enabled, pending = pending, onCheckedChange = onEnabled)
    }
}

package com.console.mobile.feature.settings

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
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
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.console.mobile.AppContainer
import com.console.mobile.core.util.formatModelName
import com.console.mobile.data.model.MODEL_ROLES
import com.console.mobile.data.model.ROLE_SMOL
import com.console.mobile.data.model.ROLE_VISION
import com.console.mobile.data.store.collectFor
import com.console.mobile.ui.components.ProviderIcon
import com.console.mobile.ui.components.common.new.ActionButton
import com.console.mobile.ui.components.common.new.TonalIconButton
import com.console.mobile.ui.components.common.new.ActionButtonKind
import com.console.mobile.ui.components.common.new.LoadingState
import com.console.mobile.ui.components.common.new.PageBottomPadding
import com.console.mobile.ui.components.common.new.PageHeader
import com.console.mobile.ui.components.common.new.PageHeaderHeight
import com.console.mobile.ui.components.common.new.ProvideHazeState
import com.console.mobile.ui.components.common.new.Section
import com.console.mobile.ui.components.common.new.SectionDivider
import com.console.mobile.ui.components.picker.ModelPickerSheet
import com.console.mobile.ui.theme.NewTheme
import dev.chrisbanes.haze.hazeSource
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.X
import kotlinx.coroutines.launch

/** Role -> (label, description), mirroring the desktop Models page. */
private data class RoleSpec(
    val role: String,
    val label: String,
    val description: String,
)

private val ROLE_SPECS =
    listOf(
        RoleSpec(ROLE_VISION, "Vision", "Image and screenshot inspection model"),
        RoleSpec(ROLE_SMOL, "Smol", "Fast model for titles, summaries and suggestions. Suggestions stay off until it is set."),
    )

/**
 * Port of settings/models_page.rs — model roles (vision / smol) resolved
 * against the provider catalog, saved through PATCH /api/settings.
 * Roles left not set fall back to the session's chat model.
 */
@Composable
fun ModelsSettings(onBack: () -> Unit) {
    val envState by AppContainer.environmentsStateHolder.state.collectAsStateWithLifecycle()
    val serverId =
        com.console.mobile.data.store
            .settingsServerId(AppContainer.settingsSelection, envState)
    val providerState by AppContainer.providerStateHolder.slices.collectFor(serverId)
    val scope = rememberCoroutineScope()
    // Pending edits, keyed by role. Null means "unset" — distinct from absent
    // (not yet loaded), so a load never clobbers a choice made before it lands.
    var pending by remember(serverId) { mutableStateOf<Map<String, String?>?>(null) }
    var sheetRole by remember { mutableStateOf<String?>(null) }

    LaunchedEffect(serverId) { serverId?.let { AppContainer.providerRepository.loadSettings(it) } }

    val loaded = providerState.modelRoles
    val drafts = pending ?: loaded
    val dirty = pending != null && MODEL_ROLES.any { role -> drafts[role] != loaded[role] }

    fun refFor(role: String): String? = drafts[role]

    fun setRef(
        role: String,
        ref: String?,
    ) {
        val next = drafts.toMutableMap()
        if (ref == null) next.remove(role) else next[role] = ref
        pending = next
    }

    ProvideHazeState { hazeState ->
        Box(modifier = Modifier.fillMaxSize().background(NewTheme.Background)) {
            Column(
                modifier =
                    Modifier
                        .fillMaxSize()
                        .hazeSource(
                            state = hazeState,
                        ).verticalScroll(rememberScrollState())
                        .padding(horizontal = 16.dp)
                        .padding(top = PageHeaderHeight, bottom = PageBottomPadding),
            ) {
                Text(
                    "Choose the model used for each harness role. Roles left not set use the chat model.",
                    color = NewTheme.TextSecondary,
                    fontSize = 14.sp,
                    modifier = Modifier.padding(horizontal = 12.dp).padding(top = 8.dp),
                )

                if (!providerState.rolesLoaded && loaded.isEmpty() && providerState.rolesError == null) {
                    LoadingState()
                    return@Column
                }

                Section("Model roles") {
                    ROLE_SPECS.forEachIndexed { index, spec ->
                        RolePickerRow(
                            spec = spec,
                            ref = refFor(spec.role),
                            onOpen = { sheetRole = spec.role },
                            onClear = { setRef(spec.role, null) },
                        )
                        if (index < ROLE_SPECS.lastIndex) SectionDivider()
                    }
                }
                ActionButton(
                    text = if (providerState.savingRoles) "Saving…" else "Save model roles",
                    kind = ActionButtonKind.Primary,
                    enabled = dirty && !providerState.savingRoles,
                    loading = providerState.savingRoles,
                    onClick = {
                        scope.launch {
                            val saved =
                                AppContainer.providerRepository.saveModelRoles(
                                    serverId ?: return@launch,
                                    MODEL_ROLES.associateWith { drafts[it] },
                                )
                            // Only drop the pending overlay once the server has
                            // accepted it; a failed save keeps the user's edits.
                            if (saved) pending = null
                        }
                    },
                    modifier = Modifier.fillMaxWidth().padding(top = 20.dp),
                )
                providerState.rolesError?.let { error ->
                    Text(
                        error,
                        color = NewTheme.Danger,
                        fontSize = 13.sp,
                        modifier = Modifier.padding(horizontal = 12.dp, vertical = 12.dp),
                    )
                }
            }
            PageHeader(title = "Models", blurred = true, onBack = onBack, modifier = Modifier.align(Alignment.TopCenter))
        }
    }

    val activeSpec = ROLE_SPECS.firstOrNull { it.role == sheetRole }
    if (activeSpec != null) {
        val ref = drafts[activeSpec.role]
        val (refProvider, refModel) = splitRef(ref)
        ModelPickerSheet(
            serverId = serverId,
            title = "Select ${activeSpec.label} Model",
            selectedModel = refModel,
            selectedProvider = refProvider,
            onDismiss = { sheetRole = null },
            onSelect = { modelId, providerId ->
                sheetRole = null
                // The server stores "provider/model"; fall back to the loaded
                // provider when the sheet reports a bare model id.
                val provider = providerId ?: refProvider
                setRef(activeSpec.role, if (provider != null) "$provider/$modelId" else modelId)
            },
            onClear = { setRef(activeSpec.role, null) },
        )
    }
}

@Composable
private fun RolePickerRow(
    spec: RoleSpec,
    ref: String?,
    onOpen: () -> Unit,
    onClear: () -> Unit,
) {
    val (provider, modelId) = splitRef(ref)
    Row(
        modifier = Modifier.fillMaxWidth().clickable(onClick = onOpen).padding(horizontal = 18.dp, vertical = 14.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(modifier = Modifier.weight(1f)) {
            Text(spec.label, color = NewTheme.TextPrimary, fontSize = 17.sp)
            Text(spec.description, color = NewTheme.TextMuted, fontSize = 13.sp, modifier = Modifier.padding(top = 1.dp))
            Row(modifier = Modifier.padding(top = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                if (modelId != null) {
                    ProviderIcon(provider = provider ?: "", sizeDp = 16)
                    Text(
                        formatModelName(modelId),
                        color = NewTheme.Accent,
                        fontSize = 14.sp,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.padding(start = 6.dp),
                    )
                } else {
                    Text(
                        "Not set",
                        color = NewTheme.TextGhost,
                        fontSize = 14.sp,
                        fontStyle = androidx.compose.ui.text.font.FontStyle.Italic,
                    )
                }
            }
        }
        if (ref != null) {
            TonalIconButton(onClick = onClear, modifier = Modifier.size(36.dp)) {
                Icon(
                    TablerIcons.Outline.X,
                    contentDescription = "Clear ${spec.label}",
                    tint = NewTheme.TextMuted,
                    modifier = Modifier.size(18.dp),
                )
            }
        }
    }
}

/** "provider/model" -> (provider, modelId); a bare id yields a null provider. */
private fun splitRef(ref: String?): Pair<String?, String?> {
    if (ref.isNullOrBlank()) return null to null
    val i = ref.indexOf('/')
    if (i <= 0) return null to ref
    return ref.substring(0, i) to ref.substring(i + 1)
}

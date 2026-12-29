package com.console.mobile.feature.chat
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Icon
import androidx.compose.material3.LoadingIndicator
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.console.mobile.core.chat.ActivityEvent
import com.console.mobile.core.chat.RunActivityState
import com.console.mobile.core.chat.RunStatus
import com.console.mobile.core.util.formatDurationMs
import com.console.mobile.data.model.ToolCall
import com.console.mobile.data.model.ToolResult
import com.console.mobile.feature.chat.markdown.CustomMarkdown
import com.console.mobile.ui.components.BrainIcon
import com.console.mobile.ui.components.ToolIcon
import com.console.mobile.ui.components.common.new.BaseSheet
import com.console.mobile.ui.theme.NewTheme
import console.v1.SessionFileChange
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.AlertTriangle
import io.github.lyxnx.compose.ui.tablericons.outline.Check
import io.github.lyxnx.compose.ui.tablericons.outline.ChevronRight
import io.github.lyxnx.compose.ui.tablericons.outline.ChevronUp
import kotlinx.coroutines.delay

internal sealed interface RenderGroup {
    val id: String

    data class Text(
        override val id: String,
        val text: String,
    ) : RenderGroup

    data class Thinking(
        override val id: String,
        val text: String,
    ) : RenderGroup

    data class Tools(
        override val id: String,
        val calls: List<ToolCall>,
        val results: List<ToolResult>,
    ) : RenderGroup

    data class ResultCards(
        override val id: String,
        val callId: String,
        val result: ToolResult,
    ) : RenderGroup
}

internal fun groupEvents(events: List<ActivityEvent>): List<RenderGroup> {
    val groups = mutableListOf<RenderGroup>()
    var calls: MutableList<ToolCall>? = null
    var results: MutableList<ToolResult>? = null
    var toolsId = ""
    // One card per artifact: an update re-renders the same page, so a second
    // card for the same path would only repeat the first.
    val shownHtml = mutableSetOf<String>()

    fun flushTools() {
        val c = calls ?: return
        groups.add(RenderGroup.Tools(toolsId, c, results.orEmpty()))
        calls = null
        results = null
    }
    for (e in events) {
        when (e) {
            is ActivityEvent.Text -> {
                flushTools()
                groups.add(RenderGroup.Text(e.id, e.text))
            }

            is ActivityEvent.Thinking -> {
                flushTools()
                groups.add(RenderGroup.Thinking(e.id, e.text))
            }

            is ActivityEvent.ToolCallEvent -> {
                val c = calls
                if (c != null && c.last().name != e.call.name) flushTools()
                if (calls == null) {
                    calls = mutableListOf()
                    results = mutableListOf()
                    toolsId = e.call.id
                }
                calls!!.add(e.call)
                if (e.result != null) results!!.add(e.result)
                var result = e.result
                if (result?.html != null && !shownHtml.add(result.html.path)) {
                    result = result.copy(html = null)
                }
                if (result != null && (result.visual != null || result.html != null || result.mcpApp != null)) {
                    flushTools()
                    groups.add(RenderGroup.ResultCards("cards-${e.call.id}", e.call.id, result))
                }
            }
        }
    }
    flushTools()
    return groups
}

/**
 * Port of components/chat/tools/run-activity.tsx.
 * Collapsible "Worked for Xs" header + grouped tool/thinking/text events.
 */
@Composable
fun RunActivity(
    activity: RunActivityState,
    running: Boolean,
    sessionId: String,
    fileChanges: List<SessionFileChange> = emptyList(),
    cwd: String? = null,
    onExpandToolCall: (messageId: String, callId: String) -> Unit = { _, _ -> },
) {
    var expanded by remember(activity.runId) { mutableStateOf(running) }
    val hasToolCalls = activity.events.any { it is ActivityEvent.ToolCallEvent }
    if (!hasToolCalls && !running) return

    val isWorking = running && activity.status == RunStatus.Working
    val groups = remember(activity.events) { groupEvents(activity.events) }

    Column(modifier = Modifier.fillMaxWidth().padding(bottom = 6.dp)) {
        if (!isWorking) {
            RunActivityHeader(
                activity = activity,
                expanded = expanded,
                onToggle = { expanded = !expanded },
            )
        }
        if (expanded) {
            groups.forEach { g ->
                RunActivityGroupItem(
                    group = g,
                    sessionId = sessionId,
                    fileChanges = fileChanges,
                    cwd = cwd,
                    onExpandToolCall = onExpandToolCall,
                )
            }
        }
    }
}

@Composable
internal fun RunActivityHeader(
    activity: RunActivityState,
    expanded: Boolean,
    onToggle: () -> Unit,
) {
    val toolCount =
        remember(activity.events) {
            activity.events.count { it is ActivityEvent.ToolCallEvent }
        }
    val summary = runSummary(activity)
    Row(
        modifier = Modifier.fillMaxWidth().clickable(onClick = onToggle).padding(vertical = 5.dp, horizontal = 2.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(summary, color = NewTheme.TextPrimary, fontSize = 12.5.sp, fontWeight = FontWeight.SemiBold)
        if (toolCount > 0) {
            Text(
                " · $toolCount ${if (toolCount == 1) "tool call" else "tool calls"}",
                color = NewTheme.TextMuted,
                fontSize = 12.sp,
            )
        }
        Spacer(Modifier.weight(1f))
        Icon(
            if (expanded) TablerIcons.Outline.ChevronUp else TablerIcons.Outline.ChevronRight,
            contentDescription = null,
            tint = NewTheme.TextMuted,
            modifier = Modifier.size(14.dp),
        )
    }
}

internal fun runSummary(activity: RunActivityState): String =
    when (activity.status) {
        RunStatus.Aborted -> "Aborted after ${formatDurationMs(activity.elapsedMs)}"
        RunStatus.Failed -> "Failed after ${formatDurationMs(activity.elapsedMs)}"
        else -> "Worked for ${formatDurationMs(activity.elapsedMs)}"
    }

/**
 * Full-height sheet for a finished run. Opened from the collapsed header so the
 * long activity log does not push the transcript around. Tool rows still expand
 * in place inside the sheet, so no second sheet is stacked on top of this one.
 */
@Composable
internal fun RunActivitySheet(
    activity: RunActivityState,
    sessionId: String,
    groups: List<RenderGroup>,
    fileChanges: List<SessionFileChange>,
    cwd: String?,
    onExpandToolCall: (messageId: String, callId: String) -> Unit,
    onDismiss: () -> Unit,
) {
    BaseSheet(
        onDismiss = onDismiss,
        title = runSummary(activity),
        scrollable = false,
        skipPartiallyExpanded = true,
    ) {
        LazyColumn(modifier = Modifier.weight(1f, fill = false)) {
            items(groups.filterNot { it is RenderGroup.ResultCards }, key = { it.id }) { group ->
                RunActivityGroupItem(
                    group = group,
                    sessionId = sessionId,
                    fileChanges = fileChanges,
                    cwd = cwd,
                    onExpandToolCall = onExpandToolCall,
                )
            }
        }
    }
}

@Composable
internal fun RunActivityGroupItem(
    group: RenderGroup,
    sessionId: String,
    fileChanges: List<SessionFileChange>,
    cwd: String?,
    onExpandToolCall: (messageId: String, callId: String) -> Unit,
) {
    when (group) {
        is RenderGroup.Thinking -> {
            CollapsibleThinking(text = group.text)
        }

        is RenderGroup.Text -> {
            CustomMarkdown(
                content = group.text,
                modifier = Modifier.padding(start = 4.dp, bottom = 8.dp),
                selectable = false,
            )
        }

        is RenderGroup.ResultCards -> return

        is RenderGroup.Tools -> {
            val byId = remember(group.results) { group.results.associateBy { it.toolCallId } }
            if (group.calls.size == 1) {
                val call = group.calls.first()
                Box(modifier = Modifier.padding(vertical = 2.dp)) {
                    ToolCallRow(
                        sessionId = sessionId,
                        call = call,
                        result = byId[call.id],
                        cwd = cwd,
                        fileChanges = fileChanges,
                        onExpandToolCall = onExpandToolCall,
                    )
                }
            } else {
                ToolGroupRow(
                    toolName = group.calls.first().displayLabel,
                    calls = group.calls,
                    results = group.results,
                    sessionId = sessionId,
                    fileChanges = fileChanges,
                    cwd = cwd,
                    onExpandToolCall = onExpandToolCall,
                )
            }
        }
    }
}

private const val RECONNECTING_LABEL_DELAY_MS = 2_000L

@Composable
fun WorkingFooterRow(
    startedAt: Long?,
    toolCount: Int,
    reconnecting: Boolean = false,
) {
    var now by remember { mutableLongStateOf(System.currentTimeMillis()) }
    LaunchedEffect(startedAt) {
        while (true) {
            delay(1000)
            now = System.currentTimeMillis()
        }
    }
    // Most drops are over at once; naming those would only flicker.
    var longDrop by remember { mutableStateOf(false) }
    LaunchedEffect(reconnecting) {
        longDrop = false
        if (reconnecting) {
            delay(RECONNECTING_LABEL_DELAY_MS)
            longDrop = true
        }
    }
    val elapsed = if (startedAt != null) (now - startedAt).coerceAtLeast(0L) else 0L
    val transition = rememberInfiniteTransition(label = "workingFooterPulse")
    val pulseAlpha =
        transition
            .animateFloat(
                initialValue = 1f,
                targetValue = 0.35f,
                animationSpec = infiniteRepeatable(tween(700), RepeatMode.Reverse),
                label = "workingFooterPulseAlpha",
            ).value

    Row(
        modifier = Modifier.fillMaxWidth().padding(vertical = 6.dp, horizontal = 2.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(
            modifier =
                Modifier
                    .size(8.dp)
                    .alpha(pulseAlpha)
                    .clip(CircleShape)
                    .background(NewTheme.Accent),
        )
        Spacer(Modifier.width(8.dp))
        Text(
            if (reconnecting && longDrop) "Reconnecting… still working" else "Working for ${formatDurationMs(elapsed)}",
            color = NewTheme.TextPrimary,
            fontSize = 12.5.sp,
            fontWeight = FontWeight.SemiBold,
        )
        if (toolCount > 0) {
            Text(
                " · $toolCount ${if (toolCount == 1) "tool call" else "tool calls"}",
                color = NewTheme.TextMuted,
                fontSize = 12.sp,
            )
        }
    }
}

@Composable
fun ToolGroupRow(
    toolName: String,
    calls: List<ToolCall>,
    results: List<ToolResult>,
    sessionId: String,
    fileChanges: List<SessionFileChange> = emptyList(),
    cwd: String? = null,
    onExpandToolCall: (messageId: String, callId: String) -> Unit = { _, _ -> },
) {
    var expanded by remember(calls.firstOrNull()?.id) { mutableStateOf(false) }
    val byId = results.associateBy { it.toolCallId }
    val anyRunning = calls.any { byId[it.id] == null }
    val anyError = calls.any { byId[it.id]?.isError == true }
    Column(
        modifier =
            Modifier
                .fillMaxWidth()
                .padding(vertical = 1.dp),
    ) {
        Row(
            modifier =
                Modifier
                    .fillMaxWidth()
                    .clickable { expanded = !expanded }
                    .padding(horizontal = 2.dp, vertical = 6.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            ToolIcon(calls.first(), sizeDp = 16)
            Spacer(Modifier.width(8.dp))
            Text(
                // The group's parameter is already the resolved display label.
                toolName,
                color = NewTheme.TextSecondary,
                fontSize = 12.sp,
                fontWeight = FontWeight.SemiBold,
            )
            Text(
                "· ${calls.size} calls",
                color = NewTheme.TextMuted,
                fontSize = 12.sp,
                modifier = Modifier.padding(start = 6.dp),
            )
            Spacer(modifier = Modifier.weight(1f))
            // Desktop checks failure before pending (toolcalls.rs group_failed /
            // group_complete): an errored group shows the alert even if other
            // calls in it are still running.
            if (anyError) {
                Icon(
                    TablerIcons.Outline.AlertTriangle,
                    contentDescription = null,
                    tint = NewTheme.Danger,
                    modifier = Modifier.size(15.dp),
                )
            } else if (anyRunning) {
                LoadingIndicator(
                    color = NewTheme.TextMuted,
                    modifier = Modifier.size(15.dp),
                )
            } else {
                Icon(
                    TablerIcons.Outline.Check,
                    contentDescription = null,
                    tint = NewTheme.Success,
                    modifier = Modifier.size(15.dp),
                )
            }
            Spacer(Modifier.width(4.dp))
            Icon(
                if (expanded) TablerIcons.Outline.ChevronUp else TablerIcons.Outline.ChevronRight,
                contentDescription = null,
                tint = NewTheme.TextMuted,
                modifier = Modifier.size(15.dp),
            )
        }
        if (expanded) {
            Column(
                modifier =
                    Modifier
                        .fillMaxWidth()
                        .padding(start = 12.dp, bottom = 4.dp),
            ) {
                calls.forEach { call ->
                    Box(modifier = Modifier.padding(vertical = 2.dp)) {
                        ToolCallRow(
                            sessionId = sessionId,
                            call = call,
                            result = byId[call.id],
                            cwd = cwd,
                            fileChanges = fileChanges,
                            onExpandToolCall = onExpandToolCall,
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun CollapsibleThinking(text: String) {
    var expanded by remember { mutableStateOf(false) }
    val preview = remember(text) { text.trimStart().take(160).replace('\n', ' ') }
    Column(modifier = Modifier.fillMaxWidth().padding(bottom = 4.dp)) {
        Row(
            modifier = Modifier.fillMaxWidth().clickable { expanded = !expanded }.padding(horizontal = 2.dp, vertical = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            BrainIcon(sizeDp = 13, tint = NewTheme.Accent)
            Spacer(Modifier.width(6.dp))
            Text("Thought", color = NewTheme.TextSecondary, fontSize = 12.sp, fontWeight = FontWeight.Medium)
            if (!expanded && preview.isNotEmpty()) {
                Text(
                    preview,
                    color = NewTheme.TextMuted,
                    fontSize = 12.sp,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f).padding(start = 6.dp, end = 6.dp),
                )
            } else {
                Spacer(Modifier.weight(1f))
            }
            Icon(
                if (expanded) TablerIcons.Outline.ChevronUp else TablerIcons.Outline.ChevronRight,
                contentDescription = null,
                tint = NewTheme.TextMuted,
                modifier = Modifier.size(13.dp),
            )
        }
        if (expanded && text.isNotEmpty()) {
            Text(
                text,
                color = NewTheme.TextSecondary,
                fontSize = 12.5.sp,
                lineHeight = 19.sp,
                modifier = Modifier.padding(start = 21.dp, top = 2.dp, bottom = 4.dp),
            )
        }
    }
}

/**
 * Visual, HTML, and MCP App cards from one tool result. Rendered in the
 * transcript at the call's place in the run timeline, and kept outside a
 * collapsed run's hidden detail so collapsing never hides the card.
 */
@Composable
fun RunResultCards(
    callId: String,
    result: ToolResult,
    sessionId: String = "",
    live: Boolean = false,
    expandedHtml: MutableMap<String, Boolean> = remember { mutableStateMapOf() },
    onOpenHtmlPreview: (com.console.mobile.data.model.HtmlArtifact) -> Unit = {},
) {
    result.visual?.let {
        com.console.mobile.feature.chat.visual
            .VisualResultCard(it)
    }
    result.html?.let {
        com.console.mobile.feature.chat.html.HtmlResultCard(
            artifact = it,
            sessionId = sessionId,
            live = live,
            expandedHtml = expandedHtml,
            onOpenPreview = onOpenHtmlPreview,
        )
    }
    result.mcpApp?.let {
        com.console.mobile.feature.chat.mcpapp.McpAppCard(
            artifact = it,
            cardKey = "mcp-app:$callId",
            sessionId = sessionId,
            live = live,
            expandedCards = expandedHtml,
            callId = callId,
            resultMessageId = result.resultMessageId,
        )
    }
}

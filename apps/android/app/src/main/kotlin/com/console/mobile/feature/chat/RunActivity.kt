package com.console.mobile.feature.chat
import com.console.mobile.feature.chat.markdown.CustomMarkdown

import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.material3.Icon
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
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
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
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.AlertTriangle
import io.github.lyxnx.compose.ui.tablericons.outline.Check
import io.github.lyxnx.compose.ui.tablericons.outline.ChevronDown
import io.github.lyxnx.compose.ui.tablericons.outline.ChevronRight
import io.github.lyxnx.compose.ui.tablericons.outline.ChevronUp
import io.github.lyxnx.compose.ui.tablericons.outline.Sparkles
import com.console.mobile.core.chat.ActivityEvent
import com.console.mobile.core.chat.RunActivityState
import com.console.mobile.core.chat.RunStatus
import com.console.mobile.core.util.formatDurationMs
import com.console.mobile.data.model.ToolCall
import com.console.mobile.data.model.ToolResult
import console.v1.SessionFileChange
import com.console.mobile.ui.components.BrainIcon
import com.console.mobile.ui.components.ToolIcon
import com.console.mobile.ui.theme.NewTheme
import kotlinx.coroutines.delay

private sealed interface RenderGroup {
    data class Text(val id: String, val text: String) : RenderGroup
    data class Thinking(val id: String, val text: String) : RenderGroup
    data class Tools(val id: String, val calls: List<ToolCall>, val results: List<ToolResult>) : RenderGroup
}

private fun groupEvents(events: List<ActivityEvent>): List<RenderGroup> {
    val groups = mutableListOf<RenderGroup>()
    for (e in events) {
        when (e) {
            is ActivityEvent.Text -> groups.add(RenderGroup.Text(e.id, e.text))
            is ActivityEvent.Thinking -> groups.add(RenderGroup.Thinking(e.id, e.text))
            is ActivityEvent.ToolCallEvent -> {
                val last = groups.lastOrNull()
                if (last is RenderGroup.Tools && last.calls.isNotEmpty() && last.calls.last().name == e.call.name) {
                    val calls = last.calls + e.call
                    val results = if (e.result != null) last.results + e.result else last.results
                    groups[groups.lastIndex] = RenderGroup.Tools(last.id, calls, results)
                } else {
                    groups.add(RenderGroup.Tools(e.call.id, listOf(e.call), if (e.result != null) listOf(e.result) else emptyList()))
                }
            }
        }
    }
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
    // Keyed only on runId: a running->idle flip (e.g. a new prompt opening the
    // next turn) must not reset a block the user already expanded or collapsed.
    var expanded by remember(activity.runId) { mutableStateOf(running) }
    var now by remember { mutableLongStateOf(System.currentTimeMillis()) }
    LaunchedEffect(running) {
        if (!running) return@LaunchedEffect
        while (true) {
            delay(1000)
            now = System.currentTimeMillis()
        }
    }
    val hasToolCalls = activity.events.any { it is ActivityEvent.ToolCallEvent }
    if (!hasToolCalls && !running) return

    val isWorking = running && activity.status == RunStatus.Working
    val elapsed = if (isWorking && activity.startedAt != null) now - activity.startedAt else activity.elapsedMs
    val toolCount = activity.events.count { it is ActivityEvent.ToolCallEvent }
    val summary = when {
        isWorking -> "Working for ${formatDurationMs(elapsed)}"
        activity.status == RunStatus.Aborted -> "Aborted after ${formatDurationMs(elapsed)}"
        activity.status == RunStatus.Failed -> "Failed after ${formatDurationMs(elapsed)}"
        else -> "Worked for ${formatDurationMs(elapsed)}"
    }
    val dotColor = when {
        isWorking -> NewTheme.Accent
        activity.status == RunStatus.Aborted || activity.status == RunStatus.Failed -> NewTheme.Danger
        else -> NewTheme.Success
    }
    val pulseAlpha = if (isWorking) {
        val transition = rememberInfiniteTransition(label = "workingPulse")
        transition.animateFloat(
            initialValue = 1f,
            targetValue = 0.35f,
            animationSpec = infiniteRepeatable(tween(700), RepeatMode.Reverse),
            label = "workingPulseAlpha",
        ).value
    } else {
        1f
    }

    val headerRow: @Composable () -> Unit = {
        Row(
            modifier = Modifier.fillMaxWidth().clickable { expanded = !expanded }.padding(vertical = 5.dp, horizontal = 2.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            if (isWorking) {
                Box(
                    modifier = Modifier
                        .size(8.dp)
                        .alpha(pulseAlpha)
                        .clip(CircleShape)
                        .background(dotColor)
                )
                Spacer(Modifier.width(8.dp))
            }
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

    Column(modifier = Modifier.fillMaxWidth().padding(bottom = 6.dp)) {
        if (!isWorking) {
            headerRow()
        }
        if (expanded) {
            val groups = groupEvents(activity.events)
            groups.forEach { g ->
                when (g) {
                    is RenderGroup.Thinking -> CollapsibleThinking(text = g.text)
                    is RenderGroup.Text -> CustomMarkdown(content = g.text, modifier = Modifier.padding(start = 4.dp, bottom = 8.dp))
                    is RenderGroup.Tools -> {
                        val byId = g.results.associateBy { it.toolCallId }
                        if (g.calls.size == 1) {
                            val call = g.calls.first()
                            Box(modifier = Modifier.padding(vertical = 2.dp)) {
                                ToolCallRow(sessionId = sessionId, call = call, result = byId[call.id], cwd = cwd, fileChanges = fileChanges, onExpandToolCall = onExpandToolCall)
                            }
                        } else {
                            ToolGroupRow(
                                toolName = g.calls.first().displayLabel,
                                calls = g.calls,
                                results = g.results,
                                sessionId = sessionId,
                                fileChanges = fileChanges,
                                cwd = cwd,
                                onExpandToolCall = onExpandToolCall,
                            )
                        }
                    }
                }
            }
        }
    }
}

@Composable
fun WorkingFooterRow(
    startedAt: Long?,
    toolCount: Int,
) {
    var now by remember { mutableLongStateOf(System.currentTimeMillis()) }
    LaunchedEffect(startedAt) {
        while (true) {
            delay(1000)
            now = System.currentTimeMillis()
        }
    }
    val elapsed = if (startedAt != null) (now - startedAt).coerceAtLeast(0L) else 0L
    val transition = rememberInfiniteTransition(label = "workingFooterPulse")
    val pulseAlpha = transition.animateFloat(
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
            modifier = Modifier
                .size(8.dp)
                .alpha(pulseAlpha)
                .clip(CircleShape)
                .background(NewTheme.Accent)
        )
        Spacer(Modifier.width(8.dp))
        Text(
            "Working for ${formatDurationMs(elapsed)}",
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
        modifier = Modifier
            .fillMaxWidth()
            .padding(vertical = 1.dp)
    ) {
        Row(
            modifier = Modifier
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
                CircularProgressIndicator(
                    color = NewTheme.TextMuted,
                    strokeWidth = 2.dp,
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
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(start = 12.dp, bottom = 4.dp)
            ) {
                calls.forEach { call ->
                    Box(modifier = Modifier.padding(vertical = 2.dp)) {
                        ToolCallRow(sessionId = sessionId, call = call, result = byId[call.id], cwd = cwd, fileChanges = fileChanges, onExpandToolCall = onExpandToolCall)
                    }
                }
            }
        }
    }
}

@Composable
private fun CollapsibleThinking(text: String) {
    var expanded by remember { mutableStateOf(false) }
    val preview = remember(text) { text.trim().replace('\n', ' ') }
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
 * Visual artifacts from a run's tool results. Rendered by the transcript as
 * its own item after the run block, not inside [RunActivity], so expanding or
 * collapsing the run never moves or hides the card.
 */
@Composable
fun RunVisuals(
    activity: RunActivityState,
    sessionId: String = "",
    onOpenHtmlPreview: (com.console.mobile.data.model.HtmlArtifact) -> Unit = {},
    onOpenHtmlEditor: (String) -> Unit = {},
) {
    activity.events.forEach { e ->
        if (e is ActivityEvent.ToolCallEvent) {
            e.result?.visual?.let { com.console.mobile.feature.chat.visual.VisualResultCard(it) }
            e.result?.html?.let {
                com.console.mobile.feature.chat.html.HtmlResultCard(
                    artifact = it,
                    sessionId = sessionId,
                    onOpenPreview = onOpenHtmlPreview,
                    onOpenEditor = onOpenHtmlEditor,
                )
            }
        }
    }
}
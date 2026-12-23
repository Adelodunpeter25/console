package com.console.mobile.feature.chat

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.console.mobile.AppContainer
import com.console.mobile.ui.components.FileIcon
import com.console.mobile.ui.theme.NewTheme
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.AlertTriangle
import io.github.lyxnx.compose.ui.tablericons.outline.ArrowUp
import io.github.lyxnx.compose.ui.tablericons.outline.Folder
import io.github.lyxnx.compose.ui.tablericons.outline.MessageChatbot
import io.github.lyxnx.compose.ui.tablericons.outline.PlayerStop
import io.github.lyxnx.compose.ui.tablericons.outline.Plus
import kotlin.math.roundToInt

internal val SEND_SIZE = 35.dp

internal val INPUT_LINE_HEIGHT = 19.sp

/** The box a mention covers on each row it touches; a long filename can wrap. */
private fun TextLayoutResult.mentionRowBoxes(seg: TransformedMention): List<Rect> {
    if (seg.tEnd > layoutInput.text.length || seg.tSlot >= seg.tEnd) return emptyList()
    val first = getLineForOffset(seg.tSlot)
    val last = getLineForOffset(seg.tEnd - 1)
    return (first..last).map { line ->
        Rect(
            left = if (line == first) getBoundingBox(seg.tSlot).left else getLineLeft(line),
            top = getLineTop(line),
            right = if (line == last) getBoundingBox(seg.tEnd - 1).right else getLineRight(line),
            bottom = getLineBottom(line),
        )
    }
}

/** The input bubble: one-line pill when idle, full composer when focused. */
@Composable
internal fun ComposerInput(
    value: String,
    fieldValue: TextFieldValue,
    mentionVisual: MentionVisual,
    onFieldValueChange: (TextFieldValue) -> Unit,
    onCoordinatesChange: (LayoutCoordinates) -> Unit,
    attach: () -> Unit,
    sessionId: String,
    running: Boolean,
    canSend: Boolean,
    onSend: () -> Unit,
    onSteer: () -> Unit,
    onStop: () -> Unit,
    /** 0 = collapsed pill, 1 = fully expanded. */
    expansion: Float,
    focusRequester: FocusRequester,
    onFocusChange: (Boolean) -> Unit,
    onTapBubble: () -> Unit,
    // Speech-to-text dictation (see DictationButton); owned by Composer.
    dictation: DictationUiState,
    dictationRecording: Boolean,
    dictationTranscribing: Boolean,
    onMicClick: () -> Unit,
    onCancelDictation: () -> Unit,
) {
    val density = androidx.compose.ui.platform.LocalDensity.current
    // Derived from the text's own line height so everything tracks the system font size.
    val lineDp = with(density) { INPUT_LINE_HEIGHT.toDp() }
    // Collapsed, the field row is exactly as tall as the send button so the pill
    // sits level with it; the padding that centres the line shrinks to the
    // normal 6dp as it expands.
    val collapsedPad = ((SEND_SIZE - lineDp) / 2).coerceAtLeast(6.dp)
    val fieldVPad =
        androidx.compose.ui.unit
            .lerp(collapsedPad, 6.dp, expansion)
    // One line when collapsed; two lines of text (three with the button row) when
    // expanded, growing to the same maximum as before as you type.
    val fieldMinHeight =
        androidx.compose.ui.unit
            .lerp(lineDp, lineDp * 2, expansion)
    val fieldMaxHeight =
        androidx.compose.ui.unit
            .lerp(lineDp, maxOf(80.dp, lineDp * 2), expansion)
    // Collapsed, the attach (+) button sits at the start and send sits at the end of the same row.
    val fieldStartPad =
        androidx.compose.ui.unit
            .lerp(SEND_SIZE + 4.dp, 8.dp, expansion)
    val fieldEndPad =
        androidx.compose.ui.unit
            .lerp(SEND_SIZE + 4.dp, 8.dp, expansion) +
            // Collapsed, the pinned waveform sits on the text row, so the
            // field gives up that much width instead of running under it.
            // Expanded, the waveform rides the bottom row below the text.
            if (dictationRecording || dictationTranscribing) {
                200.dp * (1f - expansion)
            } else {
                0.dp
            }
    // Pill when collapsed, the rounded rect when expanded; radii larger than half
    // the height are clamped, so 26dp reads as a full pill at any font scale.
    val bubbleShape =
        RoundedCornerShape(
            androidx.compose.ui.unit
                .lerp(26.dp, 20.dp, expansion),
        )
    val sessionViews by AppContainer.sessionStateHolder.views.collectAsStateWithLifecycle()
    val planOn =
        com.console.mobile.data.model.ApprovalMode
            .fromValue(sessionViews[sessionId]?.approvalMode) ==
            com.console.mobile.data.model.ApprovalMode.PlanMode
    Box(
        modifier =
            Modifier
                .fillMaxWidth()
                .clip(bubbleShape)
                .background(NewTheme.Card)
                .then(if (planOn) Modifier.planModeStripes() else Modifier)
                .onGloballyPositioned(onCoordinatesChange)
                // The whole pill is the tap target, not just the sliver of text.
                .pointerInput(Unit) { detectTapGestures { onTapBubble() } }
                .padding(horizontal = 6.dp, vertical = 6.dp),
    ) {
        Column {
            var mentionLayout by remember { mutableStateOf<TextLayoutResult?>(null) }
            var fieldHeightPx by remember { mutableStateOf(0) }
            // The editable field cannot host icon glyphs, so mention icons ride
            // as an overlay on each collapsed mention's reserved slot. The box
            // scrolls, not the field, so the overlay moves with the text.
            val fieldScroll = rememberScrollState()
            LaunchedEffect(fieldValue.selection, mentionLayout, fieldHeightPx) {
                val layout = mentionLayout ?: return@LaunchedEffect
                val caret =
                    mentionVisual.mapping
                        .originalToTransformed(fieldValue.selection.end)
                        .coerceIn(0, layout.layoutInput.text.length)
                val line = layout.getLineForOffset(caret)
                val top = layout.getLineTop(line).roundToInt()
                val bottom = layout.getLineBottom(line).roundToInt()
                if (top < fieldScroll.value) {
                    fieldScroll.scrollTo(top)
                } else if (bottom > fieldScroll.value + fieldHeightPx) {
                    fieldScroll.scrollTo(bottom - fieldHeightPx)
                }
            }
            Box(
                modifier =
                    Modifier
                        .fillMaxWidth()
                        .padding(start = fieldStartPad, end = fieldEndPad, top = fieldVPad, bottom = fieldVPad)
                        .heightIn(min = fieldMinHeight, max = fieldMaxHeight)
                        .onGloballyPositioned { fieldHeightPx = it.size.height }
                        .clipToBounds()
                        .verticalScroll(fieldScroll, enabled = fieldScroll.maxValue > 0),
            ) {
                BasicTextField(
                    value = fieldValue,
                    onValueChange = onFieldValueChange,
                    modifier = Modifier.fillMaxWidth().focusRequester(focusRequester).onFocusChanged { onFocusChange(it.isFocused) },
                    textStyle =
                        androidx.compose.ui.text.TextStyle(
                            color = NewTheme.TextPrimary,
                            fontSize = 15.sp,
                            lineHeight = INPUT_LINE_HEIGHT,
                        ),
                    cursorBrush = SolidColor(NewTheme.Accent),
                    visualTransformation = mentionVisual.asTransformation(),
                    onTextLayout = { mentionLayout = it },
                    decorationBox = { innerTextField ->
                        Box(contentAlignment = Alignment.TopStart) {
                            val layout = mentionLayout
                            val slots = mentionVisual.segments
                            if (layout != null && slots.isNotEmpty()) {
                                val density = androidx.compose.ui.platform.LocalDensity.current
                                val pillHeight = with(density) { 18.dp.toPx() }
                                slots.forEach { seg ->
                                    val accent =
                                        if (seg.state == MentionChipState.Failed) NewTheme.Danger else MentionAccent
                                    layout.mentionRowBoxes(seg).forEach { row ->
                                        Box(
                                            modifier =
                                                Modifier
                                                    .align(Alignment.TopStart)
                                                    .offset {
                                                        androidx.compose.ui.unit.IntOffset(
                                                            (row.left - 2.dp.toPx()).roundToInt(),
                                                            (row.top + (row.height - pillHeight) / 2).roundToInt(),
                                                        )
                                                    }.width(with(density) { (row.width + 5.dp.toPx()).toDp() })
                                                    .height(18.dp)
                                                    .clip(RoundedCornerShape(4.dp))
                                                    .background(accent.copy(alpha = 0.12f))
                                                    .border(1.dp, accent.copy(alpha = 0.28f), RoundedCornerShape(4.dp)),
                                        )
                                    }
                                }
                            }
                            if (value.isEmpty()) {
                                Text("Ask anything…", color = NewTheme.TextMuted, fontSize = 15.sp)
                            }
                            innerTextField()
                        }
                    },
                )
                val layout = mentionLayout
                val slots = mentionVisual.segments
                if (layout != null && slots.isNotEmpty()) {
                    val density = androidx.compose.ui.platform.LocalDensity.current
                    slots.forEach { seg ->
                        if (seg.tEnd <= layout.layoutInput.text.length && seg.tSlot < seg.tEnd) {
                            val box = layout.getBoundingBox(seg.tSlot)
                            val iconPx = with(density) { 12.dp.roundToPx() }
                            Box(
                                modifier =
                                    Modifier
                                        .offset {
                                            androidx.compose.ui.unit.IntOffset(
                                                (box.left + with(density) { 1.dp.toPx() }).roundToInt(),
                                                (box.top + (box.height - iconPx) / 2).roundToInt(),
                                            )
                                        }.size(12.dp),
                            ) {
                                if (seg.state == MentionChipState.Uploading) {
                                    androidx.compose.material3.LoadingIndicator(
                                        modifier = Modifier.size(12.dp),
                                        color = MentionAccent,
                                    )
                                } else if (seg.state == MentionChipState.Failed) {
                                    androidx.compose.material3.Icon(
                                        TablerIcons.Outline.AlertTriangle,
                                        contentDescription = null,
                                        tint = NewTheme.Danger,
                                        modifier = Modifier.size(12.dp),
                                    )
                                } else if (seg.kind == MentionKind.Model) {
                                    if (seg.provider != null) {
                                        com.console.mobile.ui.components
                                            .ProviderIcon(provider = seg.provider, sizeDp = 12)
                                    } else {
                                        com.console.mobile.ui.components
                                            .SkillIcon(sizeDp = 12)
                                    }
                                } else if (seg.kind == MentionKind.Skill) {
                                    com.console.mobile.ui.components
                                        .SkillIcon(sizeDp = 12)
                                } else if (seg.kind == MentionKind.Chat) {
                                    androidx.compose.material3.Icon(
                                        TablerIcons.Outline.MessageChatbot,
                                        contentDescription = null,
                                        tint = MentionAccent,
                                    )
                                } else if (seg.path.endsWith('/')) {
                                    androidx.compose.material3.Icon(
                                        TablerIcons.Outline.Folder,
                                        contentDescription = null,
                                        tint = MentionAccent,
                                        modifier = Modifier.size(12.dp),
                                    )
                                } else {
                                    FileIcon(filename = seg.path.substringAfterLast('/'), sizeDp = 12)
                                }
                            }
                        }
                    }
                }
            }
            // Chips only exist once expanded; attach (+) and send/mic are pinned
            // to the bottom corners so they stay visible when collapsed too.
            Collapsible(progress = expansion, modifier = Modifier.fillMaxWidth()) {
                Row(
                    modifier = Modifier.fillMaxWidth().padding(top = 2.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    // Reserves the slot the pinned attach (+) button floats over.
                    Spacer(Modifier.size(SEND_SIZE))
                    // Fills the gap so the chips stay clear of the pinned mic and
                    // send buttons; the model chip truncates rather than pushing
                    // anything off a narrow screen.
                    ThinkingChip(sessionId = sessionId, running = running)
                    Row(
                        modifier = Modifier.weight(1f).padding(horizontal = 4.dp),
                        horizontalArrangement =
                            androidx.compose.foundation.layout.Arrangement
                                .spacedBy(6.dp, Alignment.End),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        ModelChip(sessionId = sessionId, modifier = Modifier.weight(1f, fill = false))
                    }
                    // Reserves the mic + send slots the pinned controls float
                    // over, so the model picker moves aside instead of being
                    // covered. The mic zone widens while recording so the
                    // timer label never reaches the picker either.
                    val micSlot =
                        SEND_SIZE + 8.dp +
                            if (dictationRecording || dictationTranscribing) 168.dp else 0.dp
                    Spacer(Modifier.size(width = micSlot, height = SEND_SIZE))
                    // Reserves the slot the send button floats over.
                    Spacer(Modifier.size(SEND_SIZE))
                }
            }
        }
        // Pinned bottom-end: beside the text when collapsed, at the end of the
        // action row when expanded. The bubble's height animates and the button
        // rides its bottom edge, so it slides into place with no separate animation.
        // The mic pins just left of send in BOTH states — never floating over
        // the model picker (which is pushed aside by the row's reservations).
        Box(
            modifier =
                Modifier
                    .align(Alignment.BottomStart)
                    .size(SEND_SIZE)
                    .clip(CircleShape)
                    .clickable(onClickLabel = "Attach image", onClick = attach),
            contentAlignment = Alignment.Center,
        ) {
            androidx.compose.material3.Icon(
                TablerIcons.Outline.Plus,
                contentDescription = "Attach",
                tint = NewTheme.TextSecondary,
                modifier = Modifier.size(20.dp),
            )
        }
        DictationButton(
            state = dictation,
            onMicClick = onMicClick,
            onCancelDictation = onCancelDictation,
            modifier =
                Modifier
                    .align(Alignment.BottomEnd)
                    .offset(x = -(SEND_SIZE + 8.dp)),
        )
        SendStopButton(
            running = running,
            canSend = canSend,
            // A take still recording or transcribing lands in the draft after
            // the send, refilling the cleared composer; wait for it.
            waiting = dictationRecording || dictationTranscribing,
            onSend = onSend,
            onSteer = onSteer,
            onStop = onStop,
            modifier = Modifier.align(Alignment.BottomEnd),
        )
    }
}

/**
 * While a run is active the button is dual-purpose: a tap queues the typed
 * text for the next turn, a long-press steers it into the running turn now
 * (halting the current turn). With an empty composer it is the red Stop.
 */
@Composable
internal fun SendStopButton(
    running: Boolean,
    canSend: Boolean,
    onSend: () -> Unit,
    onSteer: () -> Unit,
    onStop: () -> Unit,
    modifier: Modifier = Modifier,
    waiting: Boolean = false,
) {
    // While a run is active, typed text sends (it queues for the next turn);
    // Stop shows only when there is nothing to send.
    if (running && !canSend) {
        // Same footprint as the send button so the composer doesn't resize
        // mid-send, and destructive red so the control's meaning is readable at
        // a glance rather than only from a tiny glyph.
        Box(
            modifier =
                modifier
                    .size(SEND_SIZE)
                    .clip(CircleShape)
                    .background(NewTheme.Danger)
                    .clickable(onClickLabel = "Stop", onClick = onStop),
            contentAlignment = Alignment.Center,
        ) {
            androidx.compose.material3.Icon(
                TablerIcons.Outline.PlayerStop,
                contentDescription = "Stop generating",
                tint = NewTheme.OnPrimary,
                modifier = Modifier.size(14.dp),
            )
        }
    } else {
        val haptics = LocalHapticFeedback.current
        val sendEnabled = canSend && !waiting
        Box(
            modifier =
                modifier
                    .size(SEND_SIZE)
                    .clip(CircleShape)
                    .background(if (sendEnabled) NewTheme.Primary else NewTheme.PrimaryDisabled)
                    .combinedClickable(
                        enabled = sendEnabled,
                        onClickLabel = "Send",
                        onLongClickLabel = if (running) "Steer run" else null,
                        onClick = onSend,
                        onLongClick = {
                            if (running) {
                                haptics.performHapticFeedback(HapticFeedbackType.LongPress)
                                onSteer()
                            }
                        },
                    ),
            contentAlignment = Alignment.Center,
        ) {
            androidx.compose.material3.Icon(
                TablerIcons.Outline.ArrowUp,
                contentDescription =
                    if (running) "Send (queues for next turn); long-press to steer" else null,
                tint = if (sendEnabled) NewTheme.OnPrimary else NewTheme.TextMuted,
                modifier = Modifier.size(15.dp),
            )
        }
    }
}

package com.console.mobile.feature.chat

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.console.mobile.ui.theme.NewTheme
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.Microphone
import io.github.lyxnx.compose.ui.tablericons.outline.PlayerStop

/**
 * Live mic waveform: white mirrored bars on black, newest at the right edge,
 * tiny and dim in pauses. Frozen and dimmed while transcribing.
 */
@Composable
internal fun DictationWaveform(
    levels: List<Float>,
    dimmed: Boolean,
    modifier: Modifier = Modifier,
) {
    Box(
        modifier =
            modifier
                .width(118.dp)
                .height(28.dp)
                .clip(RoundedCornerShape(8.dp))
                .background(com.console.mobile.ui.theme.NewTheme.Output)
                .padding(horizontal = 8.dp),
        contentAlignment = Alignment.Center,
    ) {
        Canvas(modifier = Modifier.fillMaxWidth().height(20.dp)) {
            if (levels.isEmpty()) return@Canvas
            val minBar = 2.4.dp.toPx()
            val barW = 2.6.dp.toPx()
            val step = barW + 3.2.dp.toPx()
            val slots = (size.width / step).toInt().coerceAtLeast(1)
            val start = (levels.size - slots).coerceAtLeast(0)
            val cy = size.height / 2f
            for (slot in 0 until slots) {
                val level = levels.getOrNull(start + slot)?.coerceIn(0.02f, 1f) ?: break
                val barH = (level * (size.height - 3.dp.toPx())).coerceAtLeast(minBar)
                val alpha = (0.22f + 0.78f * level) * if (dimmed) 0.45f else 1f
                drawRoundRect(
                    color = Color.White.copy(alpha = alpha),
                    topLeft = Offset(slot * step, cy - barH / 2f),
                    size = Size(barW, barH),
                    cornerRadius = CornerRadius(barW / 2f, barW / 2f),
                )
            }
        }
    }
}

/**
 * Voice dictation control, pinned just left of the send button. Idle: the
 * mic starts a take. Recording: the red stop control takes its place with
 * the live elapsed label. Unconfigured: dimmed and inert.
 */
@Composable
internal fun DictationButton(
    state: DictationUiState,
    onMicClick: () -> Unit,
    onCancelDictation: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val enabled = state.enabled
    val recording = state.recording
    val transcribing = state.transcribing
    val elapsedSecs = state.elapsedSecs
    val levels = state.levels
    Row(
        modifier = modifier,
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement =
            androidx.compose.foundation.layout.Arrangement
                .spacedBy(6.dp, Alignment.End),
    ) {
        if ((recording || transcribing) && levels.isNotEmpty()) {
            DictationWaveform(levels = levels, dimmed = transcribing)
        }
        if (recording) {
            Text(
                text = "%d:%02d".format(elapsedSecs / 60, elapsedSecs % 60),
                color = NewTheme.Danger,
                fontSize = 12.sp,
                fontWeight = androidx.compose.ui.text.font.FontWeight.Medium,
                modifier = Modifier.padding(end = 2.dp),
            )
        }
        when {
            recording -> {
                Box(
                    modifier =
                        Modifier
                            .size(SEND_SIZE)
                            .clip(CircleShape)
                            .background(NewTheme.Danger)
                            .combinedClickable(
                                onClickLabel = "Stop recording",
                                onLongClickLabel = "Discard recording",
                                onClick = onMicClick,
                                onLongClick = onCancelDictation,
                            ),
                    contentAlignment = Alignment.Center,
                ) {
                    androidx.compose.material3.Icon(
                        TablerIcons.Outline.PlayerStop,
                        contentDescription = "Stop recording",
                        tint = NewTheme.OnPrimary,
                        modifier = Modifier.size(14.dp),
                    )
                }
            }

            transcribing -> {
                Box(
                    modifier = Modifier.size(SEND_SIZE),
                    contentAlignment = Alignment.Center,
                ) {
                    androidx.compose.material3.LoadingIndicator(
                        color = NewTheme.TextSecondary,
                        modifier = Modifier.size(16.dp),
                    )
                }
            }

            !enabled -> {
                // Dim and inert until the server has a credential: a button
                // that fails on tap is worse than a visibly disabled one.
                Box(
                    modifier =
                        Modifier
                            .size(SEND_SIZE)
                            .clip(CircleShape)
                            .background(NewTheme.Card),
                    contentAlignment = Alignment.Center,
                ) {
                    androidx.compose.material3.Icon(
                        TablerIcons.Outline.Microphone,
                        contentDescription = "Set up Speech to Text in Settings",
                        tint = NewTheme.TextMuted.copy(alpha = 0.4f),
                        modifier = Modifier.size(16.dp),
                    )
                }
            }

            else -> {
                Box(
                    modifier =
                        Modifier
                            .size(SEND_SIZE)
                            .clip(CircleShape)
                            .background(NewTheme.Card)
                            .clickable(onClickLabel = "Record dictation", onClick = onMicClick),
                    contentAlignment = Alignment.Center,
                ) {
                    androidx.compose.material3.Icon(
                        TablerIcons.Outline.Microphone,
                        contentDescription = "Record dictation",
                        tint = NewTheme.TextSecondary,
                        modifier = Modifier.size(16.dp),
                    )
                }
            }
        }
    }
}

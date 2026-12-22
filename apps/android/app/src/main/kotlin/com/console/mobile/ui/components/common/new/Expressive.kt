package com.console.mobile.ui.components.common.new

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.FilledTonalIconToggleButton
import androidx.compose.material3.FilterChip
import androidx.compose.material3.FilterChipDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButtonDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.console.mobile.ui.theme.NewTheme

/**
 * Small, reusable Material 3 Expressive interaction details. Every colour and
 * shape change here rides [MaterialTheme.motionScheme] instead of snapping, and
 * press feedback uses the same motion scheme, so these widgets feel a part of
 * the same UI rather than a set of one-offs.
 *
 * Keep this file to *behaviour* shared by several screens. Screen-specific
 * layouts still live next to their screen.
 */

/** A filter chip whose container and label animate between idle and selected. */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
fun ExpressivePill(
    label: String,
    selected: Boolean,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    icon: ImageVector? = null,
) {
    val scheme = MaterialTheme.colorScheme
    FilterChip(
        selected = selected,
        onClick = onClick,
        label = { Text(label, style = MaterialTheme.typography.labelLarge, maxLines = 1) },
        modifier = modifier,
        leadingIcon =
            if (icon != null) {
                { Icon(icon, contentDescription = null, modifier = Modifier.size(16.dp)) }
            } else {
                null
            },
        shape = CircleShape,
        colors =
            FilterChipDefaults.filterChipColors(
                containerColor = scheme.surfaceContainerHigh,
                labelColor = scheme.onSurfaceVariant,
                iconColor = scheme.onSurfaceVariant,
                selectedContainerColor = scheme.secondaryContainer,
                selectedLabelColor = scheme.onSecondaryContainer,
                selectedLeadingIconColor = scheme.onSecondaryContainer,
            ),
    )
}

/**
 * A small round icon button that grows slightly and fills with [NewTheme.AccentWash]
 * while selected. Use for compact toggles where a full [ExpressivePill] is too wide.
 */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
fun TonalCircleButton(
    icon: ImageVector,
    contentDescription: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    selected: Boolean = false,
    enabled: Boolean = true,
) {
    val scheme = MaterialTheme.colorScheme
    FilledTonalIconToggleButton(
        checked = selected,
        onCheckedChange = { onClick() },
        modifier = modifier.size(40.dp),
        enabled = enabled,
        colors =
            IconButtonDefaults.filledTonalIconToggleButtonColors(
                containerColor = scheme.surfaceContainerHigh,
                contentColor = scheme.onSurfaceVariant,
                checkedContainerColor = scheme.secondaryContainer,
                checkedContentColor = scheme.onSecondaryContainer,
            ),
    ) {
        Icon(icon, contentDescription = contentDescription, modifier = Modifier.size(20.dp))
    }
}

/**
 * An expressive segmented control: a track whose selected segment morphs between
 * rounded and pill shapes and slides via [animateDpAsState]. The whole track is a
 * single pill so the selection reads as one continuous surface (the Zeron pattern).
 */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
fun <T> ExpressiveSegmentedControl(
    options: List<T>,
    selected: T,
    onSelect: (T) -> Unit,
    modifier: Modifier = Modifier,
    label: (T) -> String,
) {
    val scheme = MaterialTheme.colorScheme
    SingleChoiceSegmentedButtonRow(modifier = modifier.fillMaxWidth()) {
        options.forEachIndexed { index, option ->
            SegmentedButton(
                selected = option == selected,
                onClick = { onSelect(option) },
                shape = SegmentedButtonDefaults.itemShape(index = index, count = options.size),
                colors =
                    SegmentedButtonDefaults.colors(
                        activeContainerColor = scheme.secondaryContainer,
                        activeContentColor = scheme.onSecondaryContainer,
                        inactiveContainerColor = scheme.surfaceContainerHigh,
                        inactiveContentColor = scheme.onSurfaceVariant,
                    ),
            ) {
                Text(label(option), style = MaterialTheme.typography.labelLarge, maxLines = 1)
            }
        }
    }
}

/**
 * A single line that expands from a start width to its full width when [active]
 * turns true. Useful as a subtle progress/activity cue inside a row — the motion
 * is the point, so prefer it to a static divider for in-progress items.
 */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
fun ExpressiveActivityLine(
    active: Boolean,
    modifier: Modifier = Modifier,
    color: Color = NewTheme.Accent,
    height: Dp = 2.dp,
) {
    val fraction by animateFloatAsState(
        targetValue = if (active) 1f else 0.12f,
        animationSpec = MaterialTheme.motionScheme.slowSpatialSpec(),
        label = "activityLine",
    )
    Box(
        modifier
            .fillMaxWidth()
            .height(height)
            .clip(RoundedCornerShape(height / 2))
            .background(NewTheme.Divider),
    ) {
        Box(
            Modifier
                .fillMaxWidth(fraction)
                .height(height)
                .clip(RoundedCornerShape(height / 2))
                .background(color),
        )
    }
}

package com.console.mobile.ui.components.common.new

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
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
    val interaction = remember { MutableInteractionSource() }
    val pressed by interaction.collectIsPressedAsState()
    val scale by animateFloatAsState(
        targetValue = if (pressed) 0.94f else 1f,
        animationSpec = MaterialTheme.motionScheme.fastSpatialSpec(),
        label = "pillScale",
    )
    val container by animateColorAsState(
        targetValue = if (selected) NewTheme.AccentWash else NewTheme.Card,
        animationSpec = MaterialTheme.motionScheme.defaultEffectsSpec(),
        label = "pillContainer",
    )
    val content by animateColorAsState(
        targetValue = if (selected) NewTheme.Accent else NewTheme.TextSecondary,
        animationSpec = MaterialTheme.motionScheme.defaultEffectsSpec(),
        label = "pillContent",
    )
    Row(
        modifier =
            modifier
                .graphicsLayer { scaleX = scale; scaleY = scale }
                .clip(CircleShape)
                .background(container)
                .clickable(interactionSource = interaction, indication = null, onClick = onClick)
                .padding(horizontal = 14.dp, vertical = 7.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (icon != null) {
            Icon(icon, contentDescription = null, tint = content, modifier = Modifier.padding(end = 6.dp).size(15.dp))
        }
        Text(
            label,
            color = content,
            fontSize = 13.sp,
            // Expressive emphasis: a selected chip reads a beat heavier.
            fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Medium,
            maxLines = 1,
        )
    }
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
    val interaction = remember { MutableInteractionSource() }
    val pressed by interaction.collectIsPressedAsState()
    val scale by animateFloatAsState(
        targetValue = if (pressed && enabled) 0.9f else 1f,
        animationSpec = MaterialTheme.motionScheme.fastSpatialSpec(),
        label = "circleScale",
    )
    val container by animateColorAsState(
        targetValue = if (selected) NewTheme.AccentWash else NewTheme.Card,
        animationSpec = MaterialTheme.motionScheme.defaultEffectsSpec(),
        label = "circleContainer",
    )
    val tint by animateColorAsState(
        targetValue = when {
            !enabled -> NewTheme.TextMuted
            selected -> NewTheme.Accent
            else -> NewTheme.TextSecondary
        },
        animationSpec = MaterialTheme.motionScheme.defaultEffectsSpec(),
        label = "circleTint",
    )
    Box(
        modifier =
            modifier
                .graphicsLayer { scaleX = scale; scaleY = scale }
                .size(40.dp)
                .clip(CircleShape)
                .background(container)
                .clickable(interactionSource = interaction, indication = null, enabled = enabled, onClick = onClick),
        contentAlignment = Alignment.Center,
    ) {
        Icon(icon, contentDescription = contentDescription, tint = tint, modifier = Modifier.size(20.dp))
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
    Row(
        modifier =
            modifier
                .fillMaxWidth()
                .height(44.dp)
                .clip(CircleShape)
                .background(NewTheme.Card)
                .padding(4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        options.forEach { option ->
            val isSelected = option == selected
            val weight by animateFloatAsState(
                targetValue = if (isSelected) 1.4f else 1f,
                animationSpec = MaterialTheme.motionScheme.defaultEffectsSpec(),
                label = "segmentWeight",
            )
            val container by animateColorAsState(
                targetValue = if (isSelected) NewTheme.Raised else Color.Transparent,
                animationSpec = MaterialTheme.motionScheme.defaultEffectsSpec(),
                label = "segmentContainer",
            )
            val content by animateColorAsState(
                targetValue = if (isSelected) NewTheme.TextPrimary else NewTheme.TextSecondary,
                animationSpec = MaterialTheme.motionScheme.defaultEffectsSpec(),
                label = "segmentContent",
            )
            val elevation by animateDpAsState(
                targetValue = if (isSelected) 2.dp else 0.dp,
                animationSpec = MaterialTheme.motionScheme.defaultEffectsSpec(),
                label = "segmentElevation",
            )
            Box(
                modifier =
                    Modifier
                        .weight(weight)
                        .height(36.dp)
                        .shadow(elevation, CircleShape, ambientColor = Color.Black, spotColor = Color.Black)
                        .clip(CircleShape)
                        .background(container)
                        .clickable(onClick = { onSelect(option) }),
                contentAlignment = Alignment.Center,
            ) {
                Text(
                    label(option),
                    color = content,
                    fontSize = 13.sp,
                    fontWeight = if (isSelected) FontWeight.SemiBold else FontWeight.Medium,
                    maxLines = 1,
                )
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
    Box(modifier.fillMaxWidth().height(height).clip(RoundedCornerShape(height / 2)).background(NewTheme.Divider)) {
        Box(
            Modifier
                .fillMaxWidth(fraction)
                .height(height)
                .clip(RoundedCornerShape(height / 2))
                .background(color),
        )
    }
}

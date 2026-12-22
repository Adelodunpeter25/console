package com.console.mobile.ui.components.common.new

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.LocalMinimumInteractiveComponentSize
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.console.mobile.ui.theme.ConsoleEmphasized
import com.console.mobile.ui.theme.NewTheme
import dev.chrisbanes.haze.HazeState
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.ArrowLeft
import io.github.lyxnx.compose.ui.tablericons.outline.Settings

/** Header row height: a 42dp control ([HeaderButtonSize]) plus 5dp above and below. */
val PageHeaderRowHeight = 52.dp

/**
 * Full header height: the row plus the status bar it extends under, so the
 * blurred scrim covers the status bar and content scrolls beneath both.
 */
val PageHeaderHeight: Dp
    @Composable get() = PageHeaderRowHeight + WindowInsets.statusBars.asPaddingValues().calculateTopPadding()

/** Space the floating nav bar takes at the bottom: its pill plus 12dp above and below. */
val FloatingBarClearance = NavBarHeight + 24.dp

/** Set by the nav host: the bar's clearance while it is showing, zero when hidden. */
val LocalBottomBarClearance = compositionLocalOf { 0.dp }

/**
 * Bottom padding for a screen's scrolling content, so its last item can scroll
 * clear of the floating nav bar. Use this instead of a hard-coded dp.
 */
val PageBottomPadding: Dp
    @Composable get() {
        val current = LocalBottomBarClearance.current + 24.dp
        // The bar hides as soon as the route changes, while this screen is still
        // animating out. Shrinking the padding then makes a list near its end
        // scroll to refill the space, so it only ever grows while on screen.
        var widest by remember { mutableStateOf(current) }
        if (current > widest) widest = current
        return widest
    }

/**
 * Screen header: optional back button, a left-aligned title with an optional
 * subtitle, then the screen's [actions] and an optional settings cog.
 *
 * With [groupActions], two or more action buttons join into one pill and a
 * single action draws as a circle. Every header button is [HeaderButtonSize] tall.
 *
 * Supports [blurred] to render with a frosted/progressive blur background scrim.
 */
@Composable
fun PageHeader(
    title: String,
    modifier: Modifier = Modifier,
    subtitle: String? = null,
    onBack: (() -> Unit)? = null,
    showSettings: Boolean = false,
    groupActions: Boolean = true,
    onSettingsPress: (() -> Unit)? = null,
    blurred: Boolean = false,
    backgroundColor: Color = NewTheme.Background,
    blurRadius: Dp = HeaderBlurRadius,
    hazeState: HazeState? = LocalHazeState.current,
    actions: (@Composable () -> Unit)? = null,
) {
    Box(
        modifier = modifier.fillMaxWidth().height(PageHeaderHeight),
    ) {
        if (blurred) {
            BlurredHeaderScrim(backgroundColor = backgroundColor, blurRadius = blurRadius, hazeState = hazeState)
        }
        Row(
            modifier =
                Modifier
                    .fillMaxWidth()
                    .padding(
                        top = PageHeaderHeight - PageHeaderRowHeight,
                    ).height(PageHeaderRowHeight)
                    .padding(horizontal = 16.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            if (onBack != null) {
                CompositionLocalProvider(LocalHeaderButtonMode provides HeaderButtonMode.Round) {
                    HeaderIconButton(TablerIcons.Outline.ArrowLeft, "Back", onBack, Modifier.padding(end = 12.dp))
                }
            }
            Column(
                modifier = Modifier.weight(1f),
                horizontalAlignment = Alignment.Start,
            ) {
                Text(
                    text = title,
                    color = NewTheme.TextPrimary,
                    style = ConsoleEmphasized.titleLarge,
                    textAlign = TextAlign.Start,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                if (subtitle != null) {
                    Text(
                        text = subtitle,
                        color = NewTheme.TextSecondary,
                        style = MaterialTheme.typography.labelMedium,
                        textAlign = TextAlign.Start,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
            }
            if (actions != null || showSettings) {
                HeaderActions(grouped = groupActions, modifier = Modifier.padding(start = 12.dp)) {
                    actions?.invoke()
                    if (showSettings) HeaderIconButton(TablerIcons.Outline.Settings, "Settings", { onSettingsPress?.invoke() })
                }
            }
        }
    }
}

/**
 * The header's action buttons. With [grouped], two or more buttons join into
 * one connected pill. A lone button is squared to [HeaderButtonSize] instead,
 * so the pill clip draws it as a circle rather than a wide oval. Counting
 * happens at layout, so a button shown conditionally regroups on its own.
 * Without [grouped], each button is its own circle, spaced apart.
 */
@Composable
private fun HeaderActions(
    grouped: Boolean,
    modifier: Modifier = Modifier,
    content: @Composable () -> Unit,
) {
    CompositionLocalProvider(
        LocalHeaderButtonMode provides if (grouped) HeaderButtonMode.Grouped else HeaderButtonMode.Round,
        LocalMinimumInteractiveComponentSize provides Dp.Unspecified,
    ) {
        Layout(
            content = content,
            modifier = modifier.then(if (grouped) Modifier.clip(RoundedCornerShape(percent = 50)) else Modifier),
        ) { measurables, constraints ->
            val loose = constraints.copy(minWidth = 0, minHeight = 0)
            val placeables =
                if (grouped && measurables.size == 1) {
                    val side = HeaderButtonSize.roundToPx()
                    listOf(measurables[0].measure(Constraints.fixed(side, side)))
                } else {
                    measurables.map { it.measure(loose) }
                }
            val gap = if (grouped) 0 else 8.dp.roundToPx()
            val width = placeables.sumOf { it.width } + gap * (placeables.size - 1).coerceAtLeast(0)
            val height = placeables.maxOfOrNull { it.height } ?: 0
            layout(width, height) {
                var x = 0
                placeables.forEach {
                    it.placeRelative(x, (height - it.height) / 2)
                    x += it.width + gap
                }
            }
        }
    }
}

package com.console.mobile.ui.components.common.new

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBars
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.getValue
import androidx.compose.material3.LocalMinimumInteractiveComponentSize
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.draw.clip
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.console.mobile.ui.theme.ConsoleEmphasized
import com.console.mobile.ui.theme.NewTheme
import dev.chrisbanes.haze.HazeState
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.ArrowLeft
import io.github.lyxnx.compose.ui.tablericons.outline.Settings

/** Header row height: a 40dp control plus 10dp above and below. */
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
    actions: (@Composable RowScope.() -> Unit)? = null,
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
                HeaderIconButton(TablerIcons.Outline.ArrowLeft, "Back", onBack, Modifier.padding(end = 12.dp))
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
                CompositionLocalProvider(
                    LocalHeaderGroup provides groupActions,
                    LocalMinimumInteractiveComponentSize provides Dp.Unspecified,
                ) {
                    Row(
                        modifier =
                            Modifier
                                .padding(start = 12.dp)
                                .then(if (groupActions) Modifier.clip(RoundedCornerShape(percent = 50)) else Modifier),
                        horizontalArrangement = if (groupActions) Arrangement.Start else Arrangement.spacedBy(8.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        actions?.invoke(this)
                        if (showSettings) HeaderIconButton(TablerIcons.Outline.Settings, "Settings", { onSettingsPress?.invoke() })
                    }
                }
            }
        }
    }
}

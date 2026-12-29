package com.console.mobile.ui.components.common.new

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.statusBars
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.console.mobile.ui.theme.NewTheme
import dev.chrisbanes.haze.HazeProgressive
import dev.chrisbanes.haze.HazeState
import dev.chrisbanes.haze.HazeStyle
import dev.chrisbanes.haze.HazeTint
import dev.chrisbanes.haze.hazeEffect
import dev.chrisbanes.haze.rememberHazeState

/** Blur radius shared by every header scrim and bottom bar; change it here to tune them all. */
val HeaderBlurRadius: Dp = 20.dp

/** How much of the background colour is laid over the blur (0 = clear glass, 1 = solid). Shared like [HeaderBlurRadius]. */
const val HeaderBlurTintAlpha: Float = 0.7f

/** Strength of the blur over the status bar strip, so text scrolling under the clock and icons stays faintly readable instead of smeared (0 = none, 1 = full). */
const val StatusBarBlurStrength: Float = 0.35f

val LocalHazeState = compositionLocalOf<HazeState?> { null }

@Composable
fun ProvideHazeState(content: @Composable (HazeState) -> Unit) {
    val hazeState = rememberHazeState()
    CompositionLocalProvider(LocalHazeState provides hazeState) {
        content(hazeState)
    }
}

/**
 * The scrim a blurred header is drawn on: uses Haze backdrop blur when a
 * [HazeState] is provided (with a top-to-bottom progressive fade), falling back
 * to a vertical gradient scrim otherwise.
 */
@Composable
fun BoxScope.BlurredHeaderScrim(
    backgroundColor: Color = NewTheme.Background,
    blurRadius: Dp = HeaderBlurRadius,
    hazeState: HazeState? = LocalHazeState.current,
    height: Dp = PageHeaderHeight,
) {
    if (hazeState != null) {
        // The scrim is [height] tall, which includes the status bar, so
        // the strip's share of the height says where the softer part ends.
        val statusFraction =
            (WindowInsets.statusBars.asPaddingValues().calculateTopPadding() / height).coerceIn(0f, 0.9f)
        val statusMask =
            remember(statusFraction) {
                Brush.verticalGradient(
                    0f to Color.Black.copy(alpha = StatusBarBlurStrength),
                    statusFraction * 0.6f to Color.Black.copy(alpha = StatusBarBlurStrength),
                    (statusFraction + 0.15f).coerceAtMost(1f) to Color.Black,
                    1f to Color.Black,
                )
            }
        Box(
            modifier =
                Modifier
                    .matchParentSize()
                    .hazeEffect(
                        state = hazeState,
                        style =
                            HazeStyle(
                                backgroundColor = backgroundColor,
                                tint = HazeTint(backgroundColor.copy(alpha = HeaderBlurTintAlpha)),
                                blurRadius = blurRadius,
                            ),
                    ) {
                        mask = statusMask
                        progressive =
                            HazeProgressive.verticalGradient(
                                startIntensity = 1f,
                                endIntensity = 0f,
                            )
                    },
        )
    } else {
        Box(
            modifier =
                Modifier
                    .matchParentSize()
                    .background(
                        Brush.verticalGradient(
                            0.0f to backgroundColor.copy(alpha = 0.95f),
                            0.75f to backgroundColor.copy(alpha = 0.85f),
                            1.0f to backgroundColor.copy(alpha = 0.65f),
                        ),
                    ),
        )
    }
}

/**
 * A shared frosted/progressive blur container for bottom strips (such as the chat composer).
 * Renders a bottom-anchored Haze backdrop blur with a top-to-bottom progressive fade.
 */
@Composable
fun BlurredBottomBar(
    modifier: Modifier = Modifier,
    backgroundColor: Color = NewTheme.Background,
    blurRadius: Dp = HeaderBlurRadius,
    hazeState: HazeState? = LocalHazeState.current,
    content: @Composable BoxScope.() -> Unit,
) {
    Box(modifier = modifier.fillMaxWidth()) {
        if (hazeState != null) {
            Box(
                modifier =
                    Modifier
                        .matchParentSize()
                        .hazeEffect(
                            state = hazeState,
                            style =
                                HazeStyle(
                                    backgroundColor = backgroundColor,
                                    tint = HazeTint(backgroundColor.copy(alpha = HeaderBlurTintAlpha)),
                                    blurRadius = blurRadius,
                                ),
                        ) {
                            progressive =
                                HazeProgressive.verticalGradient(
                                    startIntensity = 0f,
                                    endIntensity = 1f,
                                )
                        },
            )
        } else {
            Box(
                modifier =
                    Modifier
                        .matchParentSize()
                        .background(
                            Brush.verticalGradient(
                                0.0f to backgroundColor.copy(alpha = 0.70f),
                                0.35f to backgroundColor.copy(alpha = 0.92f),
                                1.0f to backgroundColor,
                            ),
                        ),
            )
        }
        content()
    }
}

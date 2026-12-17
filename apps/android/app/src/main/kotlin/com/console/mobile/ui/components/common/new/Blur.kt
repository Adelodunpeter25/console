package com.console.mobile.ui.components.common.new

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.compositionLocalOf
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
) {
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

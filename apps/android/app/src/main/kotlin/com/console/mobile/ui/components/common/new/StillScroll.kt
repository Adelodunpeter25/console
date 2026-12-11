package com.console.mobile.ui.components.common.new

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.gestures.BringIntoViewSpec
import androidx.compose.foundation.gestures.LocalBringIntoViewSpec
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider

@OptIn(ExperimentalFoundationApi::class)
private val StillBringIntoViewSpec =
    object : BringIntoViewSpec {
        override fun calculateScrollDistance(
            offset: Float,
            size: Float,
            containerSize: Float,
        ): Float = 0f
    }

/**
 * Stop a scrollable from moving when focus lands inside it.
 *
 * Tapping a focusable row requests bring-into-view, so a row that is only half on
 * screen scrolls the rest of the way under the finger. Selection has the same
 * effect on a tall item. Neither is wanted in a list that is read and tapped
 * rather than driven by a keyboard. Must wrap the scrollable, not sit inside it:
 * the scrollable reads the spec from its own composition.
 */
@OptIn(ExperimentalFoundationApi::class)
@Composable
fun ProvideStillScroll(content: @Composable () -> Unit) {
    CompositionLocalProvider(LocalBringIntoViewSpec provides StillBringIntoViewSpec, content = content)
}

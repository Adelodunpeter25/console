package com.console.mobile.feature.home

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.LinearOutSlowInEasing
import androidx.compose.animation.core.tween
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.offset
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch
import kotlin.math.abs
import kotlin.math.roundToInt
import kotlin.math.sign

private const val SWIPE_AWAY_MS = 120

/** Material's SwipeToDismissBox has a fixed, slower settle animation, hence this one. */
@Composable
internal fun SwipeAwayBox(
    onDismiss: () -> Unit,
    content: @Composable () -> Unit,
) {
    val scope = rememberCoroutineScope()
    val offset = remember { Animatable(0f) }
    val width = remember { intArrayOf(0) }
    val distance = with(LocalDensity.current) { 56.dp.toPx() }
    val flingSpeed = with(LocalDensity.current) { 125.dp.toPx() }
    Box(
        modifier =
            Modifier
                .onSizeChanged { width[0] = it.width }
                .offset { IntOffset(offset.value.roundToInt(), 0) }
                .draggable(
                    state = rememberDraggableState { delta -> scope.launch { offset.snapTo(offset.value + delta) } },
                    orientation = Orientation.Horizontal,
                    onDragStopped = { velocity ->
                        val flung = abs(velocity) > flingSpeed
                        val dismiss = if (flung) velocity.sign == offset.value.sign else abs(offset.value) > distance
                        val target = if (dismiss) offset.value.sign * width[0] else 0f
                        offset.animateTo(target, tween(SWIPE_AWAY_MS, easing = LinearOutSlowInEasing))
                        if (dismiss) onDismiss()
                    },
                ),
    ) {
        content()
    }
}

package com.console.mobile.ui.components.common.new

import androidx.compose.foundation.Canvas
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.rotate
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp

/** Running-session mark: a dim ring, a rolling highlight, and a fixed center dot. */
@Composable
fun RollingDotSpinner(
    color: Color,
    modifier: Modifier = Modifier,
    strokeWidth: Dp = 1.9.dp,
) {
    val angle = remember { mutableFloatStateOf(0f) }
    // Frame-clock loop intentionally keeps this indeterminate spinner moving
    // when Android's animation scale is zero; a frozen arc reads as idle.
    LaunchedEffect(Unit) {
        var startNanos: Long? = null
        while (true) {
            val frameNanos = withFrameNanos { it }
            val start = startNanos ?: frameNanos.also { startNanos = it }
            angle.floatValue = ((frameNanos - start) / 1_100_000_000f * 360f) % 360f
        }
    }

    Canvas(modifier) {
        val stroke = strokeWidth.toPx()
        val radius = (size.minDimension - stroke) / 2f
        drawCircle(color = color.copy(alpha = 0.32f), radius = radius, style = Stroke(stroke))
        rotate(angle.floatValue) {
            drawArc(
                color = color,
                startAngle = 30f,
                sweepAngle = 120f,
                useCenter = false,
                style = Stroke(width = stroke, cap = StrokeCap.Round),
            )
        }
        drawCircle(color = color, radius = radius * 0.48f)
    }
}

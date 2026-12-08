package com.console.mobile.ui.components.common.new

import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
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
    val transition = rememberInfiniteTransition(label = "rolling-dot-spinner")
    val angle by transition.animateFloat(
        initialValue = 0f,
        targetValue = 360f,
        animationSpec = infiniteRepeatable(
            animation = tween(durationMillis = 1100, easing = LinearEasing),
            repeatMode = RepeatMode.Restart,
        ),
        label = "rolling-dot-angle",
    )

    Canvas(modifier) {
        val stroke = strokeWidth.toPx()
        val radius = (size.minDimension - stroke) / 2f
        drawCircle(color = color.copy(alpha = 0.32f), radius = radius, style = Stroke(stroke))
        rotate(angle) {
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

package com.console.mobile.ui.components.common.new

import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.res.vectorResource
import com.console.mobile.R

/** The desktop's globe glyph (globe.svg / ic_globe.xml), tinted by each surface that uses it. */
val GlobeIconVector: ImageVector
    @Composable get() = ImageVector.vectorResource(R.drawable.ic_globe)

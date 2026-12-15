package com.console.mobile.ui.components.common.new

import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.res.vectorResource
import com.console.mobile.R

/** The shared box glyph (box.svg / ic_box.xml), tinted by each surface that uses it. */
val BoxIconVector: ImageVector
    @Composable get() = ImageVector.vectorResource(R.drawable.ic_box)

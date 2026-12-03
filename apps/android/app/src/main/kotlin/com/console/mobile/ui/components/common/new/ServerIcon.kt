package com.console.mobile.ui.components.common.new

import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.res.vectorResource
import com.console.mobile.R

/**
 * The server icon, the same two-bar glyph the desktop uses (`server.svg`), so a
 * server reads the same on both. It is a vector drawable, so every place that
 * takes an [ImageVector] (chips, rows, headers) takes this and tints it.
 */
val ServerIconVector: ImageVector
    @Composable get() = ImageVector.vectorResource(R.drawable.ic_server)

package com.console.mobile.ui.components

import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import coil3.compose.AsyncImage
import coil3.request.ImageRequest
import coil3.svg.SvgDecoder

/** Centralized paths for the app-level SVG assets used outside file types. */
enum class AssetIconName(
    val file: String,
) {
    OpenFile("open-file.svg"),
    RevealInFileTree("reveal-in-file-tree.svg"),
    Sparkle("sparkle.svg"),
    Brain("brain.svg"),
    Computer("computer.svg"),
    ;

    val path: String get() = "file:///android_asset/icons/$file"
}

/** Loads one bundled SVG asset. Desktop keeps icon paths in IconName; this is the mobile equivalent. */
@Composable
fun AssetIcon(
    icon: AssetIconName,
    sizeDp: Int = 20,
    tint: Color? = null,
    contentDescription: String? = null,
    modifier: Modifier = Modifier,
) {
    val context = LocalContext.current
    val request =
        remember(context, icon) {
            ImageRequest
                .Builder(context)
                .data(icon.path)
                .decoderFactory(SvgDecoder.Factory())
                .build()
        }
    AsyncImage(
        model = request,
        contentDescription = contentDescription,
        colorFilter = tint?.let { ColorFilter.tint(it) },
        contentScale = ContentScale.Fit,
        modifier = modifier.size(sizeDp.dp),
    )
}

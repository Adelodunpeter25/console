package com.console.mobile.feature.files

import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.pdf.PdfRenderer
import android.net.Uri
import android.os.ParcelFileDescriptor
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.compose.ui.window.DialogWindowProvider
import androidx.core.content.FileProvider
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.media3.common.MediaItem
import androidx.media3.common.Player
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.ui.PlayerView
import coil3.compose.AsyncImage
import coil3.request.ImageRequest
import coil3.svg.SvgDecoder
import com.console.mobile.AppContainer
import com.console.mobile.data.api.ConsoleApi
import com.console.mobile.data.model.FileDetails
import com.console.mobile.data.model.FilePreviewKind
import com.console.mobile.data.model.fileDetails
import com.console.mobile.data.model.getFilePreviewBlock
import com.console.mobile.data.model.isMarkdownPath
import com.console.mobile.data.model.mimeTypeForName
import com.console.mobile.feature.chat.markdown.CustomMarkdown
import com.console.mobile.feature.chat.markdown.rememberChatFileLinkActions
import com.console.mobile.ui.code.CodeViewer
import com.console.mobile.ui.code.languageForPath
import com.console.mobile.ui.components.FileIcon
import com.console.mobile.ui.components.ImagePreviewDialog
import com.console.mobile.ui.components.common.KeepScreenOn
import com.console.mobile.ui.components.common.new.EmptyView
import com.console.mobile.ui.components.common.new.LoadingState
import com.console.mobile.ui.theme.NewTheme
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.AlertTriangle
import io.github.lyxnx.compose.ui.tablericons.outline.Code
import io.github.lyxnx.compose.ui.tablericons.outline.ExternalLink
import io.github.lyxnx.compose.ui.tablericons.outline.FileTypePdf
import io.github.lyxnx.compose.ui.tablericons.outline.PlayerPlay
import io.github.lyxnx.compose.ui.tablericons.outline.World
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import java.io.File

private const val NO_SERVER = "No server is saved"
private const val PDF_PREVIEW_MAX_BYTES = 200L * 1024 * 1024

/**
 * The preview body shared by the full-screen Files tab and the preview sheet.
 * The host owns any header, so [topPadding] is the only adjustment needed when
 * a fixed header overlaps the content. Scrolling stays inside this body.
 */
@Composable
internal fun FilePreviewBody(
    fileName: String,
    path: String,
    kind: FilePreviewKind,
    state: FilePreviewState,
    scope: CoroutineScope,
    modifier: Modifier = Modifier,
    topPadding: Dp = 0.dp,
    size: Long? = null,
    line: Int? = null,
    serverId: String? = null,
    api: ConsoleApi? = null,
    onZoomImage: (ByteArray?) -> Unit = {},
) {
    val context = LocalContext.current
    val block = if (kind == FilePreviewKind.BLOCKED) getFilePreviewBlock(fileName) else null
    val details = if (kind == FilePreviewKind.DETAILS) fileDetails(fileName, size) else null
    Box(modifier.fillMaxSize()) {
        when {
            kind == FilePreviewKind.BLOCKED && block != null -> {
                Column(
                    modifier =
                        Modifier
                            .fillMaxWidth()
                            .padding(top = topPadding)
                            .clip(RoundedCornerShape(NewTheme.CardRadius))
                            .background(NewTheme.Card)
                            .padding(20.dp),
                ) {
                    Text(block.title, color = NewTheme.TextPrimary, fontSize = 16.sp, fontWeight = FontWeight.SemiBold)
                    Text(block.message, color = NewTheme.TextSecondary, fontSize = 14.sp, modifier = Modifier.padding(top = 8.dp))
                }
            }

            kind == FilePreviewKind.VIDEO || kind == FilePreviewKind.AUDIO -> {
                val mediaUrl = state.mediaUrl
                when {
                    state.loading && mediaUrl == null -> {
                        LoadingState("Loading media…", Modifier.fillMaxSize())
                    }

                    state.error != null && mediaUrl == null -> {
                        EmptyView(
                            title = "Failed to load media",
                            description = state.error,
                            icon = TablerIcons.Outline.AlertTriangle,
                            iconTint = NewTheme.Danger,
                            modifier = Modifier.fillMaxSize(),
                        )
                    }

                    mediaUrl != null -> {
                        MediaPreview(
                            url = mediaUrl,
                            isVideo = kind == FilePreviewKind.VIDEO,
                            modifier = Modifier.fillMaxSize().padding(top = topPadding),
                        )
                    }

                    else -> {
                        LoadingState("Loading media…", Modifier.fillMaxSize())
                    }
                }
            }

            kind == FilePreviewKind.PDF -> {
                val pdfFile = state.file
                when {
                    state.loading && pdfFile == null -> {
                        LoadingState("Loading PDF…", Modifier.fillMaxSize())
                    }

                    state.error != null && pdfFile == null -> {
                        EmptyView(
                            title = "Failed to load PDF",
                            description = state.error,
                            icon = TablerIcons.Outline.AlertTriangle,
                            iconTint = NewTheme.Danger,
                            modifier = Modifier.fillMaxSize(),
                        )
                    }

                    pdfFile != null -> {
                        PdfPreview(
                            file = pdfFile,
                            fileName = fileName,
                            modifier = Modifier.fillMaxSize().padding(top = topPadding),
                            onOpenExternal = { openCopyExternally(scope, context, fileName, pdfFile) },
                        )
                    }

                    else -> {
                        LoadingState("Loading PDF…", Modifier.fillMaxSize())
                    }
                }
            }

            kind == FilePreviewKind.DETAILS && details != null -> {
                FileDetailsCard(
                    details = details,
                    fileName = fileName,
                    modifier =
                        Modifier
                            .fillMaxWidth()
                            .padding(top = topPadding)
                            .clip(RoundedCornerShape(NewTheme.CardRadius))
                            .background(NewTheme.Card)
                            .padding(20.dp),
                    onOpenExternal = { openFetchedFileExternally(scope, context, fileName, path, serverId, api) },
                )
            }

            kind == FilePreviewKind.IMAGE -> {
                when {
                    state.loading && state.bytes == null -> {
                        LoadingState("Loading image…", Modifier.fillMaxSize())
                    }

                    state.error != null && state.bytes == null -> {
                        EmptyView(
                            title = "Failed to load image",
                            description = state.error,
                            icon = TablerIcons.Outline.AlertTriangle,
                            iconTint = NewTheme.Danger,
                            modifier = Modifier.fillMaxSize(),
                        )
                    }

                    else -> {
                        Box(
                            modifier =
                                Modifier
                                    .fillMaxSize()
                                    .padding(top = topPadding)
                                    .padding(16.dp),
                            contentAlignment = Alignment.Center,
                        ) {
                            state.bytes?.let { bytes ->
                                AsyncImage(
                                    model =
                                        ImageRequest
                                            .Builder(context)
                                            .data(bytes)
                                            .decoderFactory(SvgDecoder.Factory())
                                            .build(),
                                    contentDescription = fileName,
                                    contentScale = ContentScale.Fit,
                                    modifier = Modifier.fillMaxSize().clickable { onZoomImage(bytes) },
                                )
                            }
                        }
                    }
                }
            }

            // loading is still false before the fetch starts (e.g. while the project root resolves).
            state.error == null && state.content == null -> {
                LoadingState("Loading file…", Modifier.fillMaxSize())
            }

            state.error != null && state.content == null -> {
                EmptyView(
                    title = "Failed to load file",
                    description = state.error,
                    icon = TablerIcons.Outline.AlertTriangle,
                    iconTint = NewTheme.Danger,
                    modifier = Modifier.fillMaxSize(),
                )
            }

            else -> {
                val content = state.content ?: ""
                if (isMarkdownPath(path)) {
                    // The document scrolls under the header on purpose: its scrim
                    // fades the text out as it leaves instead of cutting it off.
                    Column(
                        modifier =
                            Modifier
                                .fillMaxSize()
                                .verticalScroll(rememberScrollState())
                                .padding(top = topPadding)
                                .padding(4.dp),
                    ) {
                        CustomMarkdown(
                            content = content,
                            fileLinkActions = rememberChatFileLinkActions(serverId),
                        )
                    }
                } else {
                    // The editor fills the screen and insets its own text, so code
                    // scrolls up under the header instead of being cut off below it.
                    Box(modifier = Modifier.fillMaxSize()) {
                        CodePreview(content = content, path = path, line = line, topPadding = topPadding)
                    }
                }
            }
        }
    }
    state.zoomImage?.let { bytes ->
        ImagePreviewDialog(image = bytes, onDismiss = { onZoomImage(null) })
    }
}

/** HTML stays a page of the Files tab; inside a sheet it offers the two ways out. */
@Composable
internal fun HtmlPreviewCard(
    modifier: Modifier = Modifier,
    onFullPreview: () -> Unit,
    onEditor: () -> Unit,
) {
    Column(
        modifier =
            modifier
                .fillMaxWidth()
                .clip(RoundedCornerShape(NewTheme.CardRadius))
                .background(NewTheme.Card)
                .padding(20.dp),
    ) {
        Text("HTML page", color = NewTheme.TextPrimary, fontSize = 16.sp, fontWeight = FontWeight.SemiBold)
        Text(
            "Open the full preview to view the page, or edit its source in the Files tab.",
            color = NewTheme.TextSecondary,
            fontSize = 14.sp,
            modifier = Modifier.padding(top = 8.dp),
        )
        PreviewAction(
            text = "Open full preview",
            icon = TablerIcons.Outline.World,
            onClick = onFullPreview,
            modifier = Modifier.padding(top = 16.dp),
        )
        PreviewAction(
            text = "Open in editor",
            icon = TablerIcons.Outline.Code,
            onClick = onEditor,
            modifier = Modifier.padding(top = 8.dp),
        )
    }
}

/** Opaque files get a metadata card instead of the dead-end panel. */
@Composable
internal fun FileDetailsCard(
    details: FileDetails,
    fileName: String,
    modifier: Modifier,
    onOpenExternal: () -> Unit,
) {
    Column(modifier = modifier) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            FileIcon(filename = fileName, sizeDp = 40)
            Column(modifier = Modifier.padding(start = 16.dp)) {
                Text(
                    details.fileName,
                    color = NewTheme.TextPrimary,
                    fontSize = 16.sp,
                    fontWeight = FontWeight.SemiBold,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Text(details.label, color = NewTheme.TextSecondary, fontSize = 13.sp, modifier = Modifier.padding(top = 2.dp))
            }
        }
        if (details.fields.isNotEmpty()) {
            Column(modifier = Modifier.padding(top = 16.dp)) {
                for ((label, value) in details.fields) {
                    Row(modifier = Modifier.fillMaxWidth().padding(vertical = 4.dp)) {
                        Text(label, color = NewTheme.TextMuted, fontSize = 13.sp, modifier = Modifier.width(96.dp))
                        Text(value, color = NewTheme.TextSecondary, fontSize = 13.sp)
                    }
                }
            }
        }
        PreviewAction(
            text = "Open externally",
            icon = TablerIcons.Outline.ExternalLink,
            onClick = onOpenExternal,
            modifier = Modifier.padding(top = 16.dp),
        )
    }
}

@Composable
internal fun PreviewAction(
    text: String,
    icon: ImageVector,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    Row(
        modifier =
            modifier
                .fillMaxWidth()
                .clip(RoundedCornerShape(10.dp))
                .background(NewTheme.Raised)
                .clickable(onClick = onClick)
                .padding(vertical = 12.dp),
        horizontalArrangement = Arrangement.Center,
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(icon, contentDescription = null, tint = NewTheme.TextSecondary, modifier = Modifier.size(16.dp))
        Text(
            text,
            color = NewTheme.TextSecondary,
            fontSize = 14.sp,
            fontWeight = FontWeight.Medium,
            modifier = Modifier.padding(start = 8.dp),
        )
    }
}

/** Streams the authenticated media URL; ExoPlayer keeps range requests so seeking works. */
@Composable
internal fun MediaPreview(
    url: String,
    isVideo: Boolean,
    modifier: Modifier = Modifier,
    autoPlay: Boolean = isVideo,
) {
    val context = LocalContext.current
    val player =
        remember(url) {
            ExoPlayer.Builder(context).build().apply {
                setMediaItem(MediaItem.fromUri(url))
                prepare()
                if (autoPlay) playWhenReady = true
            }
        }
    var isPlaying by remember(player) { mutableStateOf(false) }
    var fullScreen by remember(url) { mutableStateOf(false) }
    DisposableEffect(player) {
        val listener =
            object : Player.Listener {
                override fun onIsPlayingChanged(playing: Boolean) {
                    isPlaying = playing
                }
            }
        player.addListener(listener)
        onDispose {
            player.removeListener(listener)
            player.release()
        }
    }
    // Playback should outlast the idle screen timeout, both inline and in the
    // preview sheet.
    KeepScreenOn(isPlaying)
    Box(modifier = modifier.background(Color.Black)) {
        AndroidView(
            factory = { ctx ->
                PlayerView(ctx).apply {
                    this.player = player
                    useController = true
                    resizeMode = androidx.media3.ui.AspectRatioFrameLayout.RESIZE_MODE_FIT
                    if (isVideo) {
                        setFullscreenButtonClickListener { fullScreen = true }
                    }
                }
            },
            modifier = Modifier.fillMaxSize(),
        )
        if (!isVideo) {
            Icon(
                TablerIcons.Outline.PlayerPlay,
                contentDescription = null,
                tint = Color.White.copy(alpha = 0.5f),
                modifier = Modifier.align(Alignment.Center).size(64.dp),
            )
        }
    }
    if (fullScreen && isVideo) {
        FullscreenVideoDialog(player = player, onDismiss = { fullScreen = false })
    }
}

/** Fullscreen playback over the same player, so the position never resets. */
@Composable
private fun FullscreenVideoDialog(
    player: Player,
    onDismiss: () -> Unit,
) {
    Dialog(
        onDismissRequest = onDismiss,
        properties = DialogProperties(usePlatformDefaultWidth = false),
    ) {
        val view = LocalView.current
        SideEffect {
            (view.parent as? DialogWindowProvider)?.window?.let { window ->
                WindowCompat.setDecorFitsSystemWindows(window, false)
                window.insetsController?.let { controller ->
                    controller.hide(WindowInsetsCompat.Type.systemBars())
                    controller.systemBarsBehavior =
                        WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
                }
            }
        }
        Box(modifier = Modifier.fillMaxSize().background(Color.Black)) {
            AndroidView(
                factory = { ctx ->
                    PlayerView(ctx).apply {
                        this.player = player
                        useController = true
                        resizeMode = androidx.media3.ui.AspectRatioFrameLayout.RESIZE_MODE_FIT
                        setFullscreenButtonClickListener { onDismiss() }
                    }
                },
                modifier = Modifier.fillMaxSize(),
            )
        }
    }
}

/** Renders PDF pages with the framework PdfRenderer over a copy from the raw endpoint. */
@Composable
internal fun PdfPreview(
    file: File,
    fileName: String,
    modifier: Modifier = Modifier,
    onOpenExternal: () -> Unit = {},
) {
    val tooLarge = remember(file) { file.length() > PDF_PREVIEW_MAX_BYTES }
    if (tooLarge) {
        Column(
            modifier = modifier.padding(16.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.Center,
        ) {
            Text("This PDF is too large to preview here.", color = NewTheme.TextSecondary, fontSize = 14.sp)
            Text("Open it in another app instead.", color = NewTheme.TextMuted, fontSize = 13.sp, modifier = Modifier.padding(top = 4.dp))
            PreviewAction(
                text = "Open externally",
                icon = TablerIcons.Outline.ExternalLink,
                onClick = onOpenExternal,
                modifier = Modifier.padding(top = 16.dp),
            )
        }
        return
    }
    var loadError by remember(file) { mutableStateOf<String?>(null) }
    val renderer by produceState<PdfRenderer?>(initialValue = null, file) {
        value =
            withContext(Dispatchers.IO) {
                runCatching {
                    val pfd = ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY)
                    try {
                        PdfRenderer(pfd)
                    } catch (e: Exception) {
                        pfd.close()
                        throw e
                    }
                }.onFailure { loadError = it.message ?: "Couldn't render this PDF." }.getOrNull()
            }
    }
    val pdf = renderer
    if (pdf == null) {
        if (loadError != null) {
            EmptyView(
                title = "Couldn't render this PDF",
                description = loadError,
                icon = TablerIcons.Outline.AlertTriangle,
                iconTint = NewTheme.Danger,
                modifier = modifier,
            )
        } else {
            LoadingState("Loading PDF…", modifier)
        }
        return
    }
    if (pdf.pageCount == 0) {
        EmptyView(title = "Empty PDF", description = "This file has no pages.", icon = TablerIcons.Outline.FileTypePdf, modifier = modifier)
        return
    }
    DisposableEffect(pdf) {
        onDispose { pdf.close() }
    }
    val renderLock = remember(pdf) { Mutex() }
    LazyColumn(
        modifier = modifier,
        contentPadding = PaddingValues(horizontal = 8.dp, vertical = 8.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        items(pdf.pageCount, key = { it }) { pageIndex ->
            val pageBitmap by produceState<Bitmap?>(initialValue = null, pdf, pageIndex) {
                value =
                    withContext(Dispatchers.IO) {
                        // PdfRenderer allows one open page at a time.
                        renderLock.withLock {
                            runCatching {
                                val page = pdf.openPage(pageIndex)
                                try {
                                    val width = page.width
                                    val height = page.height
                                    Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888).also { bmp ->
                                        bmp.eraseColor(android.graphics.Color.WHITE)
                                        page.render(bmp, null, null, PdfRenderer.Page.RENDER_MODE_FOR_DISPLAY)
                                    }
                                } finally {
                                    page.close()
                                }
                            }.getOrNull()
                        }
                    }
            }
            val bmp = pageBitmap
            if (bmp != null) {
                Image(
                    bitmap = bmp.asImageBitmap(),
                    contentDescription = "$fileName page ${pageIndex + 1}",
                    contentScale = ContentScale.FillWidth,
                    modifier = Modifier.fillMaxWidth().clip(RoundedCornerShape(4.dp)),
                )
            } else {
                Spacer(Modifier.fillMaxWidth().aspectRatio(0.77f))
            }
        }
    }
}

/** Where FileProvider can hand a file to another app from. */
private fun externalCopyFile(
    context: Context,
    fileName: String,
): File {
    val dir = File(context.cacheDir, "file_previews").apply { mkdirs() }
    return File(dir, fileName.replace(Regex("[^A-Za-z0-9._-]"), "_"))
}

private fun externalUri(
    context: Context,
    file: File,
): Uri = FileProvider.getUriForFile(context, "${context.packageName}.updates", file)

private fun openExternal(
    context: Context,
    fileName: String,
    uri: Uri,
) {
    val mime = mimeTypeForName(fileName) ?: "*/*"
    val intent =
        Intent(Intent.ACTION_VIEW).apply {
            setDataAndType(uri, mime)
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
        }
    runCatching { context.startActivity(Intent.createChooser(intent, "Open $fileName")) }
}

private fun openCopyExternally(
    scope: CoroutineScope,
    context: Context,
    fileName: String,
    source: File,
) {
    scope.launch {
        val uri =
            withContext(Dispatchers.IO) {
                runCatching {
                    val copy = externalCopyFile(context, fileName)
                    source.copyTo(copy, overwrite = true)
                    externalUri(context, copy)
                }.getOrNull()
            } ?: return@launch
        openExternal(context, fileName, uri)
    }
}

private fun openFetchedFileExternally(
    scope: CoroutineScope,
    context: Context,
    fileName: String,
    path: String,
    serverId: String?,
    api: ConsoleApi?,
) {
    scope.launch {
        // Opaque files have no preview bytes, so fetch them now (raw endpoint,
        // media URL as fallback for files too large for it).
        val uri =
            withContext(Dispatchers.IO) {
                runCatching {
                    val copy = externalCopyFile(context, fileName)
                    AppContainer.fsRepository.readFileRawTo(serverId ?: error(NO_SERVER), path, copy)
                    externalUri(context, copy)
                }.getOrElse { Uri.parse((api ?: error(NO_SERVER)).fsMediaUrl(path)) }
            }
        openExternal(context, fileName, uri)
    }
}

@Composable
internal fun CodePreview(
    content: String,
    path: String?,
    line: Int?,
    topPadding: Dp = 0.dp,
) {
    // Cap render size; Sora virtualizes so 2k+ line files stay smooth.
    val capped = if (content.length > 200_000) content.take(200_000) + "\n…(truncated)" else content
    val language = remember(path) { languageForPath(path) }
    CodeViewer(
        code = capped,
        language = language,
        modifier = Modifier.fillMaxSize().padding(horizontal = 4.dp).padding(bottom = 8.dp),
        contentPaddingTop = topPadding + 8.dp,
        showLineNumbers = true,
        // The screen is pure black, so the pinned gutter has to be too.
        gutterColor = NewTheme.Black,
        jumpToLine = line,
    )
}

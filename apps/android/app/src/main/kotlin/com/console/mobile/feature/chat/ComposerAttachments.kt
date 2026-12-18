package com.console.mobile.feature.chat

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Matrix
import android.media.ExifInterface
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.LoadingIndicator
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coil3.request.ImageRequest
import android.provider.OpenableColumns
import android.webkit.MimeTypeMap
import com.console.mobile.AppContainer
import com.console.mobile.data.model.ImageAttachment
import com.console.mobile.data.model.StagedFile
import com.console.mobile.data.model.newAttachmentId
import com.console.mobile.ui.components.ImagePreviewDialog
import com.console.mobile.ui.theme.NewTheme
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.FileText
import io.github.lyxnx.compose.ui.tablericons.outline.Photo
import io.github.lyxnx.compose.ui.tablericons.outline.X
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.ByteArrayOutputStream

/** Per-file memory guard, not a cap on how many you can attach. */
private const val MAX_ATTACHMENT_BYTES = 10 * 1024 * 1024
private const val THUMBNAIL_MAX_PX = 256

/** Thumbnails shown before the strip collapses the rest behind a "+N" card. */
private const val VISIBLE_ATTACHMENTS = 4

/**
 * Picks any file: images hand their bytes to the session as image attachments,
 * everything else is staged as a generic file for upload at send time. There
 * is no count cap — the strips paginate instead. A file too large to hold is
 * dropped rather than failing the whole pick; everything else is kept.
 */
@Composable
fun rememberAttachmentPicker(
    sessionId: String,
    hold: ComposerHold? = null,
    onMentioned: (String) -> Unit = {},
): () -> Unit {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val launcher =
        rememberLauncherForActivityResult(ActivityResultContracts.GetMultipleContents()) { uris: List<Uri> ->
            // The result callback fires for a cancelled pick too (empty list), so this
            // always pairs with the acquire below.
            hold?.release()
            if (uris.isEmpty()) return@rememberLauncherForActivityResult
            scope.launch {
                val split =
                    withContext(Dispatchers.IO) {
                        val images = mutableListOf<ImageAttachment>()
                        val files = mutableListOf<StagedFile>()
                        for (uri in uris) {
                            val image = readAttachment(context, uri)
                            if (image != null) {
                                images += image
                            } else {
                                readGenericFile(context, uri)?.let { files += it }
                            }
                        }
                        images to files
                    }
                if (split.first.isNotEmpty()) {
                    AppContainer.chatRepository.addAttachments(sessionId, split.first)
                    AppContainer.chatRepository.uploadImages(sessionId, split.first)
                }
                // Staged so the strip shows the rows right away, then uploaded
                // immediately — desktop parity — with a spinner per row until
                // its mention chip lands in the composer.
                if (split.second.isNotEmpty()) {
                    val repo = AppContainer.chatRepository
                    repo.addPendingFiles(sessionId, split.second)
                    repo.uploadAndMentionFiles(sessionId, split.second, onMentioned)
                }
            }
        }
    return {
        // The picker is a separate screen: keep the composer open behind it.
        hold?.acquire()
        launcher.launch("*/*")
    }
}

/** Generic staging cap, mirroring the server's 50 MB upload limit. */
private const val MAX_GENERIC_BYTES = 50 * 1024 * 1024

private fun readGenericFile(
    context: Context,
    uri: Uri,
): StagedFile? =
    try {
        // The 50 MB cap must be enforced while streaming: readBytes() loads the
        // whole file first, and a large video OOMs before the size check runs
        // (Sentry CONSOLE-ANDROID-2, a 230 MB pick crashed release 575).
        val bytes =
            context.contentResolver.openInputStream(uri)?.use { stream ->
                val out = java.io.ByteArrayOutputStream()
                val buffer = ByteArray(64 * 1024)
                var total = 0
                while (true) {
                    val read = stream.read(buffer)
                    if (read < 0) break
                    total += read
                    if (total > MAX_GENERIC_BYTES) return null
                    out.write(buffer, 0, read)
                }
                out.toByteArray()
            } ?: return null
            val fileName = displayName(context, uri) ?: "upload"
            val mimeType =
                context.contentResolver.getType(uri)?.lowercase()
                    ?: MimeTypeMap.getSingleton().getMimeTypeFromExtension(
                        fileName.substringAfterLast('.', "").lowercase(),
                    )
                    ?: "application/octet-stream"
            StagedFile(id = newAttachmentId(), fileName = fileName, bytes = bytes, mimeType = mimeType)
    } catch (_: Exception) {
        null
    }

private fun displayName(
    context: Context,
    uri: Uri,
): String? =
    try {
        context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { cursor ->
            if (cursor.moveToFirst()) {
                val idx = cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME)
                if (idx >= 0) cursor.getString(idx) else null
            } else {
                null
            }
        } ?: uri.lastPathSegment?.substringAfterLast('/')
    } catch (_: Exception) {
        null
    }

private val supportedImageMimes = setOf("image/png", "image/jpeg", "image/jpg", "image/gif", "image/webp")

private fun readAttachment(
    context: Context,
    uri: Uri,
): ImageAttachment? =
    try {
        val rawMime = context.contentResolver.getType(uri)?.lowercase() ?: "image/jpeg"
        val mime =
            when (rawMime) {
                "image/jpg" -> "image/jpeg"
                in supportedImageMimes -> rawMime
                else -> return null
            }
        context.contentResolver.openInputStream(uri)?.use { stream ->
            val bytes = stream.readBytes()
            // A memory guard, not a product limit: one oversized photo should not
            // take the app down, and the user can still attach everything else.
            if (bytes.size > MAX_ATTACHMENT_BYTES) {
                null
            } else {
                ImageAttachment(
                    id = newAttachmentId(),
                    bytes = bytes,
                    mimeType = mime,
                    thumbnailBytes = thumbnailBytes(context, uri, bytes),
                )
            }
        }
    } catch (_: Exception) {
        null
    }

/** Decode one small, correctly oriented bitmap for the picker strip. */
private fun thumbnailBytes(
    context: Context,
    uri: Uri,
    bytes: ByteArray,
): ByteArray? {
    val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
    val longest = maxOf(bounds.outWidth, bounds.outHeight)
    if (longest <= 0) return null

    var sample = 1
    while (sample * 2 * THUMBNAIL_MAX_PX <= longest) sample *= 2
    val decoded =
        BitmapFactory.decodeByteArray(
            bytes,
            0,
            bytes.size,
            BitmapFactory.Options().apply { inSampleSize = sample },
        ) ?: return null
    val orientation =
        try {
            context.contentResolver.openInputStream(uri)?.use { stream ->
                ExifInterface(stream).getAttributeInt(ExifInterface.TAG_ORIENTATION, ExifInterface.ORIENTATION_NORMAL)
            } ?: ExifInterface.ORIENTATION_NORMAL
        } catch (_: Exception) {
            ExifInterface.ORIENTATION_NORMAL
        }
    val bitmap =
        when (orientation) {
            ExifInterface.ORIENTATION_ROTATE_90 -> decoded.rotated(90f)
            ExifInterface.ORIENTATION_ROTATE_180 -> decoded.rotated(180f)
            ExifInterface.ORIENTATION_ROTATE_270 -> decoded.rotated(270f)
            else -> decoded
        }
    val output = ByteArrayOutputStream()
    try {
        if (!bitmap.compress(Bitmap.CompressFormat.JPEG, 82, output)) return null
        return output.toByteArray()
    } finally {
        output.close()
        if (bitmap !== decoded) bitmap.recycle()
        decoded.recycle()
    }
}

private fun Bitmap.rotated(degrees: Float): Bitmap {
    val matrix = Matrix().apply { postRotate(degrees) }
    return Bitmap.createBitmap(this, 0, 0, width, height, matrix, true)
}

/**
 * The thumbnail strip above the input. Shows at most [VISIBLE_ATTACHMENTS]
 * cards; anything beyond that collapses into a trailing "+N" card that expands
 * the strip to the next level. Tapping a thumbnail opens the full preview,
 * its ✕ removes just that image.
 */
@Composable
fun AttachmentStrip(
    sessionId: String,
    attachments: List<ImageAttachment>,
) {
    var preview by remember { mutableStateOf<ImageAttachment?>(null) }
    // Two levels only: the collapsed strip, and everything expanded. Collapsing
    // again happens by removing images, not by a third level.
    var expanded by remember { mutableStateOf(false) }
    val visible = if (expanded) attachments else attachments.take(VISIBLE_ATTACHMENTS)
    val hidden = attachments.size - visible.size

    Row(modifier = Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(bottom = 8.dp, start = 4.dp)) {
        visible.forEachIndexed { idx, att ->
            AttachmentCard(
                attachment = att,
                onClick = { preview = att },
                onRemove = { AppContainer.chatRepository.removeAttachment(sessionId, idx) },
            )
        }
        if (hidden > 0) {
            OverflowCard(count = hidden, onClick = { expanded = true })
        }
    }

    val current = preview
    if (current != null && attachments.contains(current)) {
        ImagePreviewDialog(image = current.bytes, onDismiss = { preview = null })
    }
}

/** Filename chips for staged generic files, under the image strip. */
@Composable
fun PendingFileStrip(
    sessionId: String,
    files: List<StagedFile>,
) {
    if (files.isEmpty()) return
    Row(modifier = Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(bottom = 8.dp, start = 4.dp)) {
        files.forEachIndexed { idx, file ->
            Row(
                modifier =
                    Modifier
                        .padding(end = 8.dp)
                        .clip(RoundedCornerShape(12.dp))
                        .background(NewTheme.Card)
                        .padding(horizontal = 10.dp, vertical = 8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                if (file.uploading) {
                    LoadingIndicator(modifier = Modifier.size(14.dp),)
                } else {
                    Icon(TablerIcons.Outline.FileText, contentDescription = null, tint = NewTheme.TextMuted, modifier = Modifier.size(16.dp))
                }
                Text(
                    file.fileName,
                    color = NewTheme.TextSecondary,
                    fontSize = 12.sp,
                    maxLines = 1,
                    modifier = Modifier.padding(horizontal = 6.dp),
                )
                if (!file.uploading) {
                    Icon(
                        TablerIcons.Outline.X,
                        contentDescription = "Remove",
                        tint = NewTheme.TextMuted,
                        modifier =
                            Modifier
                                .size(16.dp)
                                .clickable { AppContainer.chatRepository.removePendingFile(sessionId, idx) },
                    )
                }
            }
        }
    }
}

@Composable
private fun AttachmentCard(
    attachment: ImageAttachment,
    onClick: () -> Unit,
    onRemove: () -> Unit,
) {
    val shape = RoundedCornerShape(12.dp)
    Box(
        modifier =
            Modifier
                .padding(end = 8.dp)
                .size(56.dp)
                .clip(shape)
                .background(NewTheme.Card)
                .clickable(onClick = onClick),
    ) {
        val thumbnail = attachment.thumbnailBytes ?: attachment.bytes
        if (thumbnail.isNotEmpty()) {
            coil3.compose.AsyncImage(
                model =
                    ImageRequest
                        .Builder(LocalContext.current)
                        .data(thumbnail)
                        .memoryCacheKey(attachment.id)
                        .build(),
                contentDescription = "Attachment",
                modifier = Modifier.size(56.dp).clip(shape),
                contentScale = ContentScale.Crop,
            )
        } else {
            Box(modifier = Modifier.size(56.dp), contentAlignment = Alignment.Center) {
                Icon(TablerIcons.Outline.Photo, contentDescription = null, tint = NewTheme.TextMuted, modifier = Modifier.size(20.dp))
            }
        }
        if (attachment.uploading) {
            Box(
                modifier = Modifier.size(56.dp).background(Color.Black.copy(alpha = 0.35f)),
                contentAlignment = Alignment.Center,
            ) {
                LoadingIndicator(modifier = Modifier.size(18.dp))
            }
        }
        Box(
            modifier =
                Modifier
                    .align(Alignment.TopEnd)
                    .padding(2.dp)
                    .size(18.dp)
                    .clip(CircleShape)
                    .background(Color.Black.copy(alpha = 0.6f))
                    .clickable(onClick = onRemove),
            contentAlignment = Alignment.Center,
        ) {
            Icon(TablerIcons.Outline.X, contentDescription = "Remove", tint = Color.White, modifier = Modifier.size(12.dp))
        }
    }
}

/** Trailing "+N" card that reveals the rest of the attachments. */
@Composable
private fun OverflowCard(
    count: Int,
    onClick: () -> Unit,
) {
    Box(
        modifier =
            Modifier
                .size(56.dp)
                .clip(RoundedCornerShape(12.dp))
                .background(NewTheme.Card)
                .clickable(onClickLabel = "Show $count more", onClick = onClick),
        contentAlignment = Alignment.Center,
    ) {
        Text("+$count", color = NewTheme.TextSecondary, fontSize = 14.sp, fontWeight = FontWeight.Medium)
    }
}

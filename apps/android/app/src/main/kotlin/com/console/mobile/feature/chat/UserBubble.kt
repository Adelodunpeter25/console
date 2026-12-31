package com.console.mobile.feature.chat

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.LinearOutSlowInEasing
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coil3.compose.AsyncImage
import coil3.request.ImageRequest
import com.console.mobile.core.util.formatMessageTime
import com.console.mobile.core.util.formatSelectorLabel
import com.console.mobile.data.model.BrowserAnnotation
import com.console.mobile.data.model.ImagePart
import com.console.mobile.data.repo.ChatImageLoader
import com.console.mobile.ui.components.ImagePreviewDialog
import com.console.mobile.ui.components.ProviderIcon
import com.console.mobile.ui.theme.Geist
import com.console.mobile.feature.chat.markdown.WebLinkSheet
import com.console.mobile.feature.chat.markdown.isWebLink
import com.console.mobile.feature.chat.markdown.linkLongPress
import com.console.mobile.feature.chat.markdown.rememberFileLinkMenuState
import com.console.mobile.ui.theme.NewTheme
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.Bell
import io.github.lyxnx.compose.ui.tablericons.outline.Bolt
import io.github.lyxnx.compose.ui.tablericons.outline.Calendar
import com.console.mobile.feature.chat.markdown.record

/** Brand tint for a provider mark, mirroring desktop's provider_color; null keeps the full-color asset. */
private fun providerBrandTint(provider: String): androidx.compose.ui.graphics.Color? =
    when (provider.lowercase()) {
        "claude", "anthropic" -> {
            androidx.compose.ui.graphics
                .Color(0xFFD97757)
        }

        "deepseek" -> {
            androidx.compose.ui.graphics
                .Color(0xFF4D6BFE)
        }

        "antigravity", "google" -> {
            null
        }

        else -> {
            NewTheme.TextPrimary
        }
    }

private const val SEND_ANIMATION_MS = 180
private val SendRise = 10.dp

// A prompt the user just sent is stamped with the local clock, while history
// carries old timestamps, so age alone separates the two without any state.
private const val JUST_SENT_WINDOW_MS = 2_000L

/** Right-aligned user message: attachments, mention text, 4-line fold, copy. */
@Composable
fun UserBubble(
    sessionId: String,
    content: String,
    createdAt: Long?,
    attachments: List<ImagePart> = emptyList(),
    annotations: List<BrowserAnnotation> = emptyList(),
    contextFiles: List<String> = emptyList(),
    displayText: String? = null,
    resolvedMentions: List<com.console.mobile.data.model.ResolvedMention> = emptyList(),
    planMode: Boolean = false,
    source: String? = null,
    sourceProvider: String? = null,
    /** Still on its way to the server. */
    sending: Boolean = false,
) {
    val context = LocalContext.current
    var preview by remember { mutableStateOf<ByteArray?>(null) }
    var expanded by remember(content) { mutableStateOf(false) }
    var hasOverflow by remember(content) { mutableStateOf(false) }
    // Starts settled unless the message was sent a moment ago; remembered, so
    // scrolling a row back into view never replays it.
    val settle =
        remember {
            val age = createdAt?.let { System.currentTimeMillis() - it }
            Animatable(if (age != null && age in 0..JUST_SENT_WINDOW_MS) 0f else 1f)
        }
    LaunchedEffect(Unit) {
        if (settle.value < 1f) settle.animateTo(1f, tween(SEND_ANIMATION_MS, easing = LinearOutSlowInEasing))
    }
    val messageFromTitle = source?.removePrefix("Message from ")?.takeIf { it.isNotEmpty() && source != it }
    Column(
        modifier =
            Modifier.fillMaxWidth().padding(bottom = 10.dp).graphicsLayer {
                alpha = settle.value
                translationY = (1f - settle.value) * SendRise.toPx()
            },
        horizontalAlignment = Alignment.End,
    ) {
        if (messageFromTitle != null) {
            BoxWithConstraints(modifier = Modifier.align(Alignment.End)) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    modifier = Modifier.widthIn(max = maxWidth * 0.85f).padding(bottom = 6.dp, end = 2.dp),
                ) {
                    Text(
                        "Message from",
                        color = NewTheme.TextMuted,
                        fontSize = 12.sp,
                    )
                    if (!sourceProvider.isNullOrBlank() &&
                        com.console.mobile.core.icons
                            .getProviderIconKey(sourceProvider) != null
                    ) {
                        ProviderIcon(
                            provider = sourceProvider,
                            sizeDp = 14,
                            tint = providerBrandTint(sourceProvider),
                            modifier = Modifier.padding(start = 5.dp),
                        )
                    } else {
                        Icon(
                            TablerIcons.Outline.Bolt,
                            contentDescription = null,
                            tint = NewTheme.Accent,
                            modifier = Modifier.size(13.dp).padding(start = 5.dp),
                        )
                    }
                    Text(
                        messageFromTitle,
                        color = NewTheme.TextPrimary,
                        fontSize = 13.sp,
                        fontWeight = FontWeight.Medium,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f, fill = false).padding(start = 5.dp),
                    )
                }
            }
        }
        BoxWithConstraints(modifier = Modifier.align(Alignment.End)) {
            Column(
                modifier =
                    Modifier
                        .widthIn(min = 64.dp, max = maxWidth * 0.85f)
                        .clip(RoundedCornerShape(20.dp))
                        .background(NewTheme.UserBubble)
                        .then(if (planMode) Modifier.planModeStripes() else Modifier)
                        .padding(horizontal = 16.dp, vertical = 12.dp),
            ) {
                val sourceBadge =
                    when {
                        source == "automation" -> TablerIcons.Outline.Calendar to "Scheduled run"
                        source == "webhook" -> TablerIcons.Outline.Bolt to "Webhook event"
                        source.isNullOrEmpty() || source.startsWith("Message from ") -> null
                        else -> TablerIcons.Outline.Bell to source
                    }
                if (sourceBadge != null) {
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        modifier = Modifier.padding(bottom = 4.dp),
                    ) {
                        Icon(
                            sourceBadge.first,
                            contentDescription = null,
                            tint = NewTheme.Accent,
                            modifier = Modifier.size(13.dp),
                        )
                        Text(
                            sourceBadge.second,
                            color = NewTheme.Accent,
                            fontSize = 11.sp,
                            fontWeight = FontWeight.SemiBold,
                            modifier = Modifier.padding(start = 5.dp),
                        )
                    }
                }
                if (attachments.isNotEmpty() || annotations.isNotEmpty()) {
                    Row(
                        modifier = Modifier.padding(bottom = 6.dp),
                        horizontalArrangement =
                            androidx.compose.foundation.layout.Arrangement
                                .spacedBy(8.dp),
                    ) {
                        attachments.forEach { att ->
                            LazyImageThumbnail(
                                sessionId = sessionId,
                                data = att.data,
                                contentDescription = "Attachment",
                                onLoaded = { preview = it },
                            )
                        }
                        annotations.forEach { ann ->
                            val label =
                                remember(ann) {
                                    when {
                                        ann.componentName != null && ann.sourceLocation != null -> "<${ann.componentName} />  •  ${ann.sourceLocation}"
                                        ann.componentName != null -> "<${ann.componentName} />"
                                        ann.sourceLocation != null -> ann.sourceLocation
                                        else -> formatSelectorLabel(ann.selector)
                                    }
                                }
                            val shot = ann.screenshotBase64
                            when {
                                shot == null -> {
                                    ThumbnailPlaceholder(label)
                                }

                                ChatImageLoader.refOf(shot) != null -> {
                                    LazyImageThumbnail(
                                        sessionId = sessionId,
                                        data = shot,
                                        contentDescription = label,
                                        onLoaded = { preview = it },
                                    )
                                }

                                else -> {
                                    LazyInlineThumbnail(
                                        data = shot,
                                        contentDescription = label,
                                        onLoaded = { preview = it },
                                    )
                                }
                            }
                        }
                    }
                }
                if (content.isNotEmpty() || displayText != null) {
                    val bubble =
                        remember(content, contextFiles, displayText, resolvedMentions) {
                            if (displayText != null) {
                                com.console.mobile.core.util
                                    .bubbleMentionsFromResolved(displayText, resolvedMentions)
                                    .first
                            } else {
                                com.console.mobile.core.util
                                    .resolveBubbleMentions(content, contextFiles)
                            }
                        }
                    val displayContent = bubble.text
                    val fileMentions = bubble.fileMentions
                    val skillMentions =
                        if (displayText != null) {
                            bubble.skillMentions
                        } else {
                            remember(displayContent, contextFiles) {
                                val parsed =
                                    com.console.mobile.core.util
                                        .parseSkillMentions(displayContent)
                                if (contextFiles.isEmpty()) parsed else parsed.filter { "skill:${it.name}" in contextFiles }
                            }
                        }
                    val chatMentions =
                        if (displayText != null) {
                            bubble.chatMentions
                        } else {
                            remember(displayContent) {
                                com.console.mobile.core.util
                                    .parseChatMentions(displayContent)
                            }
                        }
                    val maxLines = if (expanded) Int.MAX_VALUE else 4
                    val modelMentions = bubble.modelMentions
                    val noMentions = fileMentions.isEmpty() && skillMentions.isEmpty() && chatMentions.isEmpty() && modelMentions.isEmpty()
                    val bubbleLinks = remember(displayContent) {
                        com.console.mobile.feature.chat.markdown.BARE_WEB_URL_REGEX.findAll(displayContent)
                            .map { trimmed -> com.console.mobile.feature.chat.markdown.trimmedBareUrl(trimmed.value) to trimmed.range.first }
                            .filter { it.first.isNotEmpty() }
                            .toList()
                    }
                    var pressedUrl by remember(displayContent) { mutableStateOf<String?>(null) }
                    val linkMenuState = rememberFileLinkMenuState()
                    if (noMentions) {
                        val annotated = remember(displayContent, bubbleLinks) {
                            buildAnnotatedString {
                                var c = 0
                                for ((url, at) in bubbleLinks) {
                                    if (at > c) append(displayContent, c, at)
                                    pushLink(LinkAnnotation.Url(url, BUBBLE_LINK_STYLES))
                                    append(url)
                                    pop()
                                    c = at + url.length
                                }
                                if (c < displayContent.length) append(displayContent, c, displayContent.length)
                            }
                        }
                        Text(
                            annotated,
                            color = NewTheme.OnUserBubble,
                            fontFamily = Geist,
                            fontSize = 17.sp,
                            lineHeight = 23.sp,
                            maxLines = maxLines,
                            overflow = TextOverflow.Ellipsis,
                            onTextLayout = { textLayoutResult ->
                                if (!expanded) {
                                    hasOverflow = textLayoutResult.hasVisualOverflow || textLayoutResult.lineCount > 4
                                }
                                linkMenuState.record(textLayoutResult)
                            },
                            modifier = Modifier.linkLongPress(linkMenuState, annotated, accepts = { isWebLink(it) }) { pressedUrl = it },
                        )
                    } else {
                        val (annotated, inlineContent) =
                            mentionAnnotatedString(
                                displayContent,
                                fileMentions,
                                skillMentions,
                                chatMentions,
                                modelMentions,
                            )
                        Text(
                            annotated,
                            inlineContent = inlineContent,
                            color = NewTheme.OnUserBubble,
                            fontFamily = Geist,
                            fontSize = 17.sp,
                            lineHeight = 23.sp,
                            maxLines = maxLines,
                            overflow = TextOverflow.Ellipsis,
                            onTextLayout = { textLayoutResult ->
                                if (!expanded) {
                                    hasOverflow = textLayoutResult.hasVisualOverflow || textLayoutResult.lineCount > 4
                                }
                                linkMenuState.record(textLayoutResult)
                            },
                            modifier = Modifier.linkLongPress(linkMenuState, annotated, accepts = { isWebLink(it) }) { pressedUrl = it },
                        )
                    }
                    WebLinkSheet(url = pressedUrl, onDismiss = { pressedUrl = null })
                    if (hasOverflow) {
                        Text(
                            text = if (expanded) "Show less" else "Show more",
                            color = NewTheme.Accent,
                            fontSize = 13.sp,
                            fontWeight = FontWeight.SemiBold,
                            modifier =
                                Modifier
                                    .padding(top = 6.dp)
                                    .clickable { expanded = !expanded },
                        )
                    }
                }
            }
        }
        Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.padding(top = 4.dp, end = 2.dp)) {
            Text(if (sending) "Sending…" else formatMessageTime(createdAt ?: System.currentTimeMillis()), color = NewTheme.TextMuted, fontSize = 12.sp)
            if (content.isNotEmpty()) {
                CopyButton(text = content, context = context)
            }
        }
    }
    val current = preview
    if (current != null) {
        ImagePreviewDialog(image = current, onDismiss = { preview = null })
    }
}

/** Loads a cached attachment thumbnail when the row is composed. */
@Composable
private fun LazyImageThumbnail(
    sessionId: String,
    data: String,
    contentDescription: String,
    onLoaded: (ByteArray) -> Unit,
) {
    var bytes by remember(data) { mutableStateOf<ByteArray?>(null) }
    var failed by remember(data) { mutableStateOf(false) }
    var attempt by remember(data) { androidx.compose.runtime.mutableIntStateOf(0) }
    LaunchedEffect(sessionId, data, attempt) {
        val loaded = ChatImageLoader.loadAttachment(sessionId, data)
        bytes = loaded
        failed = loaded == null
    }
    Thumbnail(
        bytes = bytes,
        cacheKey = ChatImageLoader.attachmentKey(sessionId, data),
        contentDescription = contentDescription,
        label = if (failed) "Image unavailable — tap to retry" else "Loading…",
        onLoaded = onLoaded,
        onRetry = if (failed) ({ attempt++ }) else null,
    )
}

/** Inline annotation screenshots stay off the compose path and out of the cache churn. */
@Composable
private fun LazyInlineThumbnail(
    data: String,
    contentDescription: String,
    onLoaded: (ByteArray) -> Unit,
) {
    var bytes by remember(data) { mutableStateOf<ByteArray?>(null) }
    var failed by remember(data) { mutableStateOf(false) }
    var attempt by remember(data) { androidx.compose.runtime.mutableIntStateOf(0) }
    LaunchedEffect(data, attempt) {
        val loaded = ChatImageLoader.loadInline(data)
        bytes = loaded
        failed = loaded == null
    }
    Thumbnail(
        bytes = bytes,
        cacheKey = ChatImageLoader.inlineKey(data),
        contentDescription = contentDescription,
        label = if (failed) "Image unavailable — tap to retry" else "Loading…",
        onLoaded = onLoaded,
        onRetry = if (failed) ({ attempt++ }) else null,
    )
}

@Composable
private fun Thumbnail(
    bytes: ByteArray?,
    cacheKey: String,
    contentDescription: String,
    label: String,
    onLoaded: (ByteArray) -> Unit,
    onRetry: (() -> Unit)? = null,
) {
    val loaded = bytes
    if (loaded != null) {
        val context = LocalContext.current
        AsyncImage(
            model =
                ImageRequest
                    .Builder(context)
                    .data(loaded)
                    .memoryCacheKey(cacheKey)
                    .build(),
            contentDescription = contentDescription,
            modifier =
                Modifier
                    .size(80.dp)
                    .clip(RoundedCornerShape(12.dp))
                    .clickable { onLoaded(loaded) },
            contentScale = ContentScale.Crop,
        )
    } else {
        ThumbnailPlaceholder(label, onClick = onRetry)
    }
}

@Composable
private fun ThumbnailPlaceholder(
    label: String,
    onClick: (() -> Unit)? = null,
) {
    androidx.compose.foundation.layout.Box(
        modifier =
            Modifier
                .size(80.dp)
                .clip(RoundedCornerShape(12.dp))
                .background(NewTheme.Raised)
                .then(if (onClick != null) Modifier.clickable { onClick() } else Modifier)
                .padding(6.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            text = label,
            color = NewTheme.OnUserBubble.copy(alpha = 0.8f),
            fontSize = 10.5.sp,
            lineHeight = 14.sp,
            maxLines = 3,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

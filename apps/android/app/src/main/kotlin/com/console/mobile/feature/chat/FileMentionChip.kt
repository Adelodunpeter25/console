package com.console.mobile.feature.chat

import androidx.compose.foundation.layout.size
import androidx.compose.foundation.text.InlineTextContent
import androidx.compose.foundation.text.appendInlineContent
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.Placeholder
import androidx.compose.ui.text.PlaceholderVerticalAlign
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.input.OffsetMapping
import androidx.compose.ui.text.input.TransformedText
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import com.console.mobile.core.util.FileMention
import com.console.mobile.feature.chat.markdown.BARE_WEB_URL_REGEX
import com.console.mobile.feature.chat.markdown.trimmedBareUrl
import com.console.mobile.ui.components.FileIcon
import com.console.mobile.ui.theme.ConsoleMonoFamily
import com.console.mobile.ui.theme.NewTheme
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.Folder
import io.github.lyxnx.compose.ui.tablericons.outline.MessageChatbot

/** Accent for file-mention pills, matching the desktop theme accent. */
internal val MentionAccent = NewTheme.Accent

/**
 * Annotated bubble text: the `@` is replaced by an inline file icon and only
 * the filename renders (accent pill), while the full `@path` stays in the
 * underlying string. Returns the string plus the inline-content map for [Text].
 */
@Composable
fun mentionAnnotatedString(
    content: String,
    fileMentions: List<FileMention>,
    skillMentions: List<com.console.mobile.core.util.SkillMention> = emptyList(),
    chatMentions: List<com.console.mobile.core.util.ChatMention> = emptyList(),
    modelMentions: List<com.console.mobile.core.util.ModelMention> = emptyList(),
): Pair<AnnotatedString, Map<String, InlineTextContent>> {
    val items = mutableListOf<MentionItem>()
    for (m in fileMentions) items += MentionItem(m.range, m.path, m.path.trimEnd('/').substringAfterLast('/'), MentionKind.File)
    for (s in skillMentions) items += MentionItem(s.range, "/${s.name}", s.name, MentionKind.Skill)
    for (c in chatMentions) items += MentionItem(c.range, "\${c.slug}", c.slug, MentionKind.Chat)
    for (m in modelMentions) items += MentionItem(m.range, "#${m.modelId}", m.modelId, MentionKind.Model, m.provider)
    items.sortBy { it.range.first }

    val inlineContent =
        items
            .mapIndexed { index, item ->
                val key = "mention-icon-$index"
                key to
                    InlineTextContent(
                        Placeholder(width = 0.85.em, height = 0.85.em, placeholderVerticalAlign = PlaceholderVerticalAlign.TextCenter),
                    ) {
                        if (item.kind == MentionKind.Model) {
                            if (item.provider != null) {
                                com.console.mobile.ui.components
                                    .ProviderIcon(provider = item.provider, sizeDp = 12)
                            } else {
                                com.console.mobile.ui.components
                                    .SkillIcon(sizeDp = 12, modifier = Modifier.size(12.dp))
                            }
                        } else if (item.kind == MentionKind.Skill) {
                            com.console.mobile.ui.components
                                .SkillIcon(sizeDp = 12, modifier = Modifier.size(12.dp))
                        } else if (item.kind == MentionKind.Chat) {
                            androidx.compose.material3.Icon(
                                TablerIcons.Outline.MessageChatbot,
                                contentDescription = null,
                                tint = MentionAccent,
                                modifier = Modifier.size(12.dp),
                            )
                        } else if (item.text.endsWith('/')) {
                            androidx.compose.material3.Icon(
                                TablerIcons.Outline.Folder,
                                contentDescription = null,
                                tint = MentionAccent,
                                modifier = Modifier.size(12.dp),
                            )
                        } else {
                            FileIcon(filename = item.displayText, sizeDp = 12, modifier = Modifier.size(12.dp))
                        }
                    }
            }.toMap()
    val annotated =
        buildAnnotatedString {
            var cursor = 0
            items.forEachIndexed { index, item ->
                val at = item.range.first.coerceIn(0, content.length)
                val end = (item.range.last + 1).coerceIn(at, content.length)
                if (at >= cursor) {
                    appendUserPromptUrls(content, cursor, at)
                    appendInlineContent("mention-icon-$index", "[icon]")
                    withStyle(
                        SpanStyle(
                            color = MentionAccent,
                            background = MentionAccent.copy(alpha = 0.10f),
                            fontSize = 14.sp,
                        ),
                    ) {
                        append(item.displayText)
                    }
                    cursor = end
                }
            }
            appendUserPromptUrls(content, cursor, content.length)
        }
    return annotated to inlineContent
}


/** Bare web URLs in a user prompt render underlined (bubble text color, no
 * accent) and clickable, like assistant links; mention chips keep their ranges. */
private fun AnnotatedString.Builder.appendUserPromptUrls(src: String, start: Int, end: Int) {
    var cursor = start
    for (m in BARE_WEB_URL_REGEX.findAll(src.substring(start, end))) {
        val url = trimmedBareUrl(m.value)
        if (url.isEmpty()) continue
        val urlStart = start + m.range.first
        if (urlStart > cursor) append(src, cursor, urlStart)
        pushLink(LinkAnnotation.Url(url, BUBBLE_LINK_STYLES))
        append(url)
        pop()
        cursor = urlStart + url.length
    }
    if (cursor < end) append(src, cursor, end)
}

internal val BUBBLE_LINK_STYLES =
    TextLinkStyles(style = SpanStyle(textDecoration = TextDecoration.Underline))


/**
 * One collapsed mention in transformed composer text: original `@path`
 * range plus the transformed slot (icon space) and filename range.
 */
enum class MentionKind { File, Skill, Chat, Model }

/** A chip whose backing upload has not resolved: spinner while in flight, red when failed. */
enum class MentionChipState { Uploading, Failed }

internal data class TransformedMention(
    val oStart: Int,
    val oEnd: Int,
    val tSlot: Int,
    val tStart: Int,
    val tEnd: Int,
    val path: String,
    val kind: MentionKind = MentionKind.File,
    val provider: String? = null,
    val state: MentionChipState? = null,
) {
    val label: String get() = if (kind == MentionKind.Skill) path else path.substringAfterLast('/')
}

/** Transformed text plus per-mention segments, shared by the styling transformation and the icon overlay. */
internal data class MentionVisual(
    val text: AnnotatedString,
    val mapping: OffsetMapping,
    val segments: List<TransformedMention>,
)

/**
 * Composer styling: each `@path` mention renders as a reserved icon slot (4
 * non-breaking spaces so the icon never wraps away from its filename,
 * ~16dp) followed by just its filename in accent color — the `@` and parent
 * directories are hidden. Length-changing, so cursor offsets are mapped both
 * ways. The slot at [TransformedMention.tSlot] is where the composer overlays
 * the file icon inside the pill.
 */
private const val MENTION_ICON_SLOT = "\u00A0\u00A0\u00A0\u00A0"

internal data class MentionItem(
    val range: IntRange,
    val text: String,
    val displayText: String,
    val kind: MentionKind,
    val provider: String? = null,
    val state: MentionChipState? = null,
)

internal fun buildMentionVisual(
    original: String,
    fileMentions: List<FileMention>,
    skillMentions: List<com.console.mobile.core.util.SkillMention> = emptyList(),
    chatMentions: List<com.console.mobile.core.util.ChatMention> = emptyList(),
    modelMentions: List<com.console.mobile.core.util.ModelMention> = emptyList(),
    uploadingPaths: Set<String> = emptySet(),
    failedPaths: Set<String> = emptySet(),
    uploadPercent: Map<String, Int> = emptyMap(),
): MentionVisual {
    val items = mutableListOf<MentionItem>()
    for (m in fileMentions) {
        val state =
            when {
                m.path in failedPaths -> MentionChipState.Failed
                m.path in uploadingPaths -> MentionChipState.Uploading
                else -> null
            }
        val display =
            if (state == MentionChipState.Uploading) {
                "${m.path.trimEnd('/').substringAfterLast('/')} · ${uploadPercent[m.path] ?: 0}%"
            } else {
                m.path.trimEnd('/').substringAfterLast('/')
            }
        items += MentionItem(m.range, m.path, display, MentionKind.File, state = state)
    }
    // The `$`/`/` prefixes are payload, not display: the chip shows just
    // the slug/name while the underlying text keeps the prefix.
    for (s in skillMentions) {
        items += MentionItem(s.range, "/${s.name}", s.name, MentionKind.Skill)
    }
    for (c in chatMentions) {
        items += MentionItem(c.range, "\${c.slug}", c.slug, MentionKind.Chat)
    }
    for (m in modelMentions) {
        items += MentionItem(m.range, "#${m.modelId}", m.modelId, MentionKind.Model, m.provider)
    }
    items.sortBy { it.range.first }
    if (items.isEmpty() || original.isEmpty()) {
        return MentionVisual(
            AnnotatedString(original),
            OffsetMapping.Identity,
            emptyList(),
        )
    }
    val segs = ArrayList<TransformedMention>(items.size)
    val out = StringBuilder()
    var cursor = 0
    for (m in items) {
        val s = m.range.first.coerceIn(0, original.length)
        val e = (m.range.last + 1).coerceIn(s, original.length)
        if (s < cursor) continue
        out.append(original, cursor, s)
        val tSlot = out.length
        out.append(MENTION_ICON_SLOT)
        val tStart = out.length
        out.append(m.displayText)
        segs += TransformedMention(s, e, tSlot, tStart, out.length, m.text, m.kind, m.provider, m.state)
        cursor = e
    }
    out.append(original, cursor, original.length)
    val styled =
        buildAnnotatedString {
            append(out.toString())
            for (seg in segs) {
                val accent = if (seg.state == MentionChipState.Failed) NewTheme.Danger else MentionAccent
                addStyle(
                    SpanStyle(
                        color = accent,
                        fontFamily = ConsoleMonoFamily,
                    ),
                    seg.tStart,
                    seg.tEnd,
                )
            }
        }
    val mapping =
        object : OffsetMapping {
            // The pill is atomic: taps inside it land on an edge, typing never
            // lands mid-path.
            override fun originalToTransformed(offset: Int): Int {
                for (seg in segs) {
                    when {
                        offset < seg.oStart -> return offset + (seg.tSlot - seg.oStart)
                        offset == seg.oStart -> return seg.tSlot
                        offset < seg.oEnd -> return seg.tSlot
                        offset == seg.oEnd -> return seg.tEnd
                    }
                }
                val last = segs.lastOrNull() ?: return offset
                return offset + (last.tEnd - last.oEnd)
            }

            override fun transformedToOriginal(offset: Int): Int {
                for (seg in segs) {
                    when {
                        offset < seg.tSlot -> return offset - (seg.tSlot - seg.oStart)
                        offset <= seg.tStart -> return seg.oStart
                        offset < seg.tEnd -> return seg.oStart
                        offset == seg.tEnd -> return seg.oEnd
                    }
                }
                val last = segs.lastOrNull() ?: return offset
                return offset - (last.tEnd - last.oEnd)
            }
        }
    return MentionVisual(styled, mapping, segs)
}

/** Fixed visual (precomputed for the current buffer) as a transformation. */
internal fun MentionVisual.asTransformation() = VisualTransformation { TransformedText(text, mapping) }

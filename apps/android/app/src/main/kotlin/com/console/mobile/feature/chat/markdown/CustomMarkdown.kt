package com.console.mobile.feature.chat.markdown

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.InlineTextContent
import androidx.compose.foundation.text.appendInlineContent
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalTextToolbar
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.Placeholder
import androidx.compose.ui.text.PlaceholderVerticalAlign
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.DpOffset
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.console.mobile.SharedNative
import com.console.mobile.core.util.BARE_FILE_PATH_REGEX
import com.console.mobile.core.util.BARE_FILE_URL_REGEX
import com.console.mobile.core.util.FILE_LINK_PREFIX
import com.console.mobile.core.util.PageTitles
import com.console.mobile.core.util.bareWebUrls
import com.console.mobile.core.util.faviconHostOrNull
import com.console.mobile.core.util.fileLinkTarget
import com.console.mobile.core.util.filePathFromLink
import com.console.mobile.core.util.filePathOrNull
import com.console.mobile.core.util.isBareFilePathMatch
import com.console.mobile.core.util.stripLineSuffix
import com.console.mobile.core.util.withLineSuffix
import com.console.mobile.data.repo.ChatImageLoader
import com.console.mobile.feature.chat.visual.ChatImageSlot
import com.console.mobile.feature.chat.visual.ImageLoad
import com.console.mobile.feature.files.rememberFilePreviewContext
import com.console.mobile.ui.code.highlightCode
import com.console.mobile.ui.components.Favicon
import com.console.mobile.ui.components.FileIcon
import com.console.mobile.ui.components.ImagePreviewDialog
import com.console.mobile.ui.theme.ConsoleMonoFamily
import com.console.mobile.ui.theme.Geist
import com.console.mobile.ui.theme.NewTheme
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.Check
import io.github.lyxnx.compose.ui.tablericons.outline.Copy
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import org.intellij.markdown.IElementType
import org.intellij.markdown.MarkdownElementTypes
import org.intellij.markdown.MarkdownTokenTypes
import org.intellij.markdown.ast.ASTNode
import org.intellij.markdown.flavours.gfm.GFMElementTypes
import org.intellij.markdown.flavours.gfm.GFMFlavourDescriptor
import org.intellij.markdown.flavours.gfm.GFMTokenTypes
import org.intellij.markdown.parser.MarkdownParser

/** Format selected text as a markdown blockquote with a trailing blank line. */
internal fun formatCiteQuote(text: String): String {
    val trimmed = text.trim()
    if (trimmed.isEmpty()) return ""
    return trimmed.lines().joinToString("\n") { "> $it" } + "\n\n"
}

/** Native markdown renderer used by chat, tools, subagents, and the file viewer. */
@Composable
fun CustomMarkdown(
    content: String,
    modifier: Modifier = Modifier,
    streaming: Boolean = false,
    // The chat transcript owns one transcript-wide SelectionContainer, so its
    // blocks opt out; standalone viewers keep their own.
    selectable: Boolean = true,
    onReply: ((String) -> Unit)? = null,
    color: Color? = null,
    /** When set, long-pressing a file path link opens this Open/Download menu. */
    fileLinkActions: FileLinkActions? = null,
) {
    if (content.isBlank()) return
    val view = LocalView.current

    @Suppress("DEPRECATION")
    val clipboardManager = LocalClipboardManager.current
    val toolbar =
        remember(view, onReply) {
            SelectionActionToolbar(view, onReply) { clipboardManager.getText()?.text.orEmpty() }
        }
    DisposableEffect(toolbar) { onDispose { toolbar.hide() } }

    val body: @Composable () -> Unit = {
        // The parser object survives token updates. Streaming updates only replace
        // the unstable tail when possible; completed blocks retain their model.
        val parser = remember { StreamingMarkdownParser() }
        // A title arriving later must rebuild blocks that were parsed without it.
        val pageTitlesVersion = PageTitles.version
        val fileStatusVersion = FileLinkStatus.version
        val fileScope = rememberFilePreviewContext()
        val blocks =
            remember(content, streaming, pageTitlesVersion, fileStatusVersion) {
                parser.update(content, streaming, pageTitlesVersion, fileStatusVersion)
            }
        // Only settled text is looked up, so a URL still streaming in is never fetched.
        LaunchedEffect(content, streaming, fileScope.serverId, fileScope.projectRoot) {
            if (!streaming) {
                bareWebUrls(content).forEach(PageTitles::request)
                FileLinkStatus.requestAll(content)
            }
        }
        Column(Modifier.fillMaxWidth()) {
            MdBlocks(blocks, color ?: NewTheme.TextPrimary, 16.sp, 22.sp, 6.dp, streaming)
            // The cursor rides the last text-like block; only a non-text tail
            // (table, image, quote) needs the standalone caret below it.
            if (streaming && !blocks.lastOrNull().takesStreamingCursor()) {
                Text("▍", color = NewTheme.TextMuted, fontSize = 14.sp)
            }
        }
    }

    CompositionLocalProvider(LocalFileLinkLongPress provides fileLinkActions) {
        if (selectable) {
            CompositionLocalProvider(LocalTextToolbar provides toolbar) {
                SelectionContainer(modifier = modifier) { body() }
            }
        } else {
            CompositionLocalProvider(LocalTextToolbar provides toolbar) {
                androidx.compose.foundation.layout
                    .Box(modifier) { body() }
            }
        }
    }
}

private fun MdBlock?.takesStreamingCursor(): Boolean = this is MdBlock.Paragraph || this is MdBlock.Heading || this is MdBlock.Code

@Composable
private fun MdBlocks(
    blocks: List<MdBlock>,
    color: Color,
    size: TextUnit,
    lineHeight: TextUnit,
    gap: Dp,
    streaming: Boolean = false,
) {
    // Content-derived keys keep settled blocks' composition (and their
    // stateful children — images, favicons) stable while the streamed tail
    // grows; a running ordinal disambiguates identical blocks.
    val seen = HashMap<String, Int>()
    blocks.forEachIndexed { index, block ->
        val base = blockKeyBase(block)
        val ordinal = seen.merge(base, 1, Int::plus) ?: 1
        key("$base#$ordinal") {
            MdBlockView(block, color, size, lineHeight, gap, streaming, index == blocks.lastIndex)
        }
    }
}

private fun blockKeyBase(block: MdBlock): String =
    when (block) {
        is MdBlock.Code -> "code/${block.language}/${block.code.hashCode()}"
        is MdBlock.Image -> "image/${block.url}/${block.alt.hashCode()}"
        is MdBlock.Math -> "math/${block.expression.hashCode()}/${block.display}"
        is MdBlock.Heading -> "heading/${block.level}/${block.text.text.hashCode()}"
        is MdBlock.Quote -> "quote/${block.blocks.hashCode()}"
        is MdBlock.Rule -> "rule"
        is MdBlock.ListBlock -> "list/${block.ordered}/${block.start}/${block.items.hashCode()}"
        is MdBlock.Table -> "table/${block.header.hashCode()}/${block.rows.hashCode()}"
        is MdBlock.Paragraph -> "paragraph/${block.text.text.hashCode()}"
    }

@Composable
private fun MdBlockView(
    block: MdBlock,
    color: Color,
    size: TextUnit,
    lineHeight: TextUnit,
    gap: Dp,
    streaming: Boolean = false,
    isLast: Boolean = false,
) {
    // The streaming caret rides the tail of a text-like block; non-text
    // blocks fall back to the standalone caret CustomMarkdown renders.
    val cursor = streaming && isLast
    when (block) {
        is MdBlock.Code -> {
            CodeBlock(block.language, block.code, cursor, streaming)
        }

        is MdBlock.Image -> {
            MarkdownImage(block.url, block.alt)
        }

        is MdBlock.Math -> {
            Latex(block.expression, block.display)
        }

        is MdBlock.Heading -> {
            val shown = if (cursor) block.text + AnnotatedString("▍") else block.text
            LinkMenus(shown) { linkModifier, onLayout ->
                Text(
                    shown,
                    inlineContent = rememberInlineContent(block.text),
                    color = NewTheme.TextPrimary,
                    fontFamily = Geist,
                    fontSize =
                        when (block.level) {
                            1 -> 22.sp
                            2 -> 19.sp
                            3 -> 17.sp
                            4 -> 16.sp
                            5 -> 15.sp
                            else -> 14.sp
                        },
                    lineHeight =
                        when (block.level) {
                            1 -> 28.sp
                            2 -> 25.sp
                            3 -> 23.sp
                            4 -> 22.sp
                            5 -> 21.sp
                            else -> 20.sp
                        },
                    fontWeight = if (block.level <= 2) FontWeight.Bold else FontWeight.SemiBold,
                    onTextLayout = onLayout,
                    modifier = Modifier.padding(top = 8.dp, bottom = 4.dp).then(linkModifier),
                )
            }
        }

        is MdBlock.Quote -> {
            Row(
                Modifier.fillMaxWidth().padding(vertical = 6.dp),
                verticalAlignment = Alignment.Top,
            ) {
                Box(Modifier.width(2.dp).fillMaxHeight().background(NewTheme.QuoteBar))
                Column(Modifier.padding(start = 10.dp)) {
                    MdBlocks(block.blocks, NewTheme.TextSecondary, 14.sp, TextUnit.Unspecified, 4.dp)
                }
            }
        }

        MdBlock.Rule -> {
            Box(
                Modifier
                    .fillMaxWidth()
                    .padding(vertical = 12.dp)
                    .background(NewTheme.Divider)
                    .height(1.dp),
            )
        }

        is MdBlock.ListBlock -> {
            ListView(block, color)
        }

        is MdBlock.Table -> {
            TableView(block)
        }

        is MdBlock.Paragraph -> {
            MarkdownTextBlock(block.text, color, size, lineHeight, gap, cursor)
        }
    }
}

@Composable
private fun MarkdownTextBlock(
    text: AnnotatedString,
    color: Color,
    size: TextUnit,
    lineHeight: TextUnit,
    gap: Dp,
    cursor: Boolean = false,
) {
    val inlineContent = rememberInlineContent(text)
    val shown = if (cursor) text + AnnotatedString("▍") else text
    LinkMenus(shown) { linkModifier, onLayout ->
        Text(
            text = shown,
            color = color,
            fontFamily = Geist,
            fontSize = size,
            lineHeight = lineHeight,
            inlineContent = inlineContent,
            onTextLayout = onLayout,
            modifier = Modifier.fillMaxWidth().padding(bottom = gap).then(linkModifier),
        )
    }
}

/**
 * Long-press menus for the links in [text]: Copy URL / Open in browser on web
 * links everywhere, and Open / Reveal / Download on file links where the host
 * registered [LocalFileLinkLongPress]. A quick tap still opens the link.
 */
@Composable
private fun LinkMenus(
    text: AnnotatedString,
    content: @Composable (Modifier, (TextLayoutResult) -> Unit) -> Unit,
) {
    if (!text.hasLinkAnnotations(0, text.length)) {
        content(Modifier) {}
        return
    }
    val files = LocalFileLinkLongPress.current
    val state = rememberFileLinkMenuState()
    var pressed by remember { mutableStateOf<String?>(null) }
    val modifier =
        Modifier.linkLongPress(
            state,
            text,
            accepts = { url -> isWebLink(url) || (files != null && filePathFromLink(url) != null) },
        ) { url -> pressed = url }
    content(modifier) { result -> state.record(result) }
    val path = pressed?.let(::filePathFromLink)
    if (files != null && path != null) {
        FileLinkSheet(
            path = path,
            onDismiss = { pressed = null },
            onOpen = files.open,
            onDownload = files.download,
            onReveal = files.reveal,
        )
    } else {
        WebLinkSheet(url = pressed?.takeIf(::isWebLink), onDismiss = { pressed = null })
    }
}

/** Inline placeholders (latex, file icons, favicons) referenced by [text]. */
@Composable
private fun rememberInlineContent(text: AnnotatedString): Map<String, InlineTextContent> {
    // Sizes need typesetting, which is composable-scoped; collect them first, then build the map once.
    val sizes = text.getStringAnnotations(TAG_LATEX, 0, text.length).associate { it.item to rememberInlineMathSize(it.item) }
    return remember(text, sizes) { buildInlineContent(text, sizes) }
}

private fun buildInlineContent(
    text: AnnotatedString,
    sizes: Map<String, InlineMathSize>,
): Map<String, InlineTextContent> {
    val out = HashMap<String, InlineTextContent>()
    text.getStringAnnotations(TAG_LATEX, 0, text.length).forEach { a ->
        val size = sizes.getValue(a.item)
        out[a.item] =
            InlineTextContent(
                Placeholder(size.widthSp.sp, size.heightSp.sp, PlaceholderVerticalAlign.Center),
                children = { Latex(a.item, false) },
            )
    }
    text.getStringAnnotations(TAG_ICON, 0, text.length).forEach { a ->
        val value = a.item.substringAfter(':')
        out[a.item] =
            InlineTextContent(
                Placeholder(21.sp, 16.sp, PlaceholderVerticalAlign.Center),
                children = {
                    // Icon at the start of a wider box: the empty tail is the gap before the label.
                    Box(Modifier.fillMaxSize(), contentAlignment = Alignment.CenterStart) {
                        if (a.item.startsWith("file:")) FileIcon(filename = value, sizeDp = 14) else Favicon(host = value, sizeDp = 14)
                    }
                },
            )
    }
    return out
}

private const val TAG_LATEX = "latex"
private const val TAG_ICON = "icon"

/** Icon placeholder + a space, so the label never touches it. */
private fun AnnotatedString.Builder.appendIcon(
    kind: String,
    value: String,
) {
    val id = "$kind:$value"
    appendInlineContent(id, " ")
    addStringAnnotation(TAG_ICON, id, length - 1, length)
    append(' ')
}

@Composable
private fun MarkdownImage(
    url: String,
    alt: String,
) {
    // Workspace paths (no scheme) resolve against the session cwd and load
    // through the authenticated fs endpoint; remote URLs use Coil.
    val path =
        com.console.mobile.core.util
            .chatImagePath(url)
    if (path != null) {
        com.console.mobile.feature.chat.visual
            .WorkspaceImage(path = path, alt = alt.ifBlank { null })
        return
    }
    val isData = url.startsWith("data:", ignoreCase = true)
    val key = if (isData) ChatImageLoader.dataUriKey(url) else url
    var attempt by remember(url) { androidx.compose.runtime.mutableIntStateOf(0) }
    val load by produceState<ImageLoad>(ImageLoad.Loading, url, attempt) {
        value =
            if (isData) {
                ChatImageLoader.loadDataUri(url)?.let { ImageLoad.Ready(it) } ?: ImageLoad.Failed
            } else {
                ImageLoad.Ready(url)
            }
    }
    var preview by remember { mutableStateOf<Any?>(null) }
    Column(Modifier.fillMaxWidth().padding(vertical = 8.dp), horizontalAlignment = Alignment.CenterHorizontally) {
        ChatImageSlot(load, key, alt.ifBlank { null }, onClick = { preview = it }, onRetry = { attempt++ })
        if (alt.isNotBlank()) {
            Text(
                alt,
                color = NewTheme.TextMuted,
                fontSize = 12.sp,
                textAlign = TextAlign.Center,
                modifier = Modifier.fillMaxWidth().padding(top = 4.dp),
            )
        }
    }
    preview?.let { ImagePreviewDialog(image = it, onDismiss = { preview = null }) }
}

@Composable
private fun ListView(
    block: MdBlock.ListBlock,
    color: Color,
) {
    Column(Modifier.padding(vertical = 2.dp)) {
        block.items.forEachIndexed { i, item ->
            val marker =
                when {
                    item.checked != null -> if (item.checked) "☑" else "☐"
                    block.ordered -> "${block.start + i}."
                    else -> "•"
                }
            Row(Modifier.padding(vertical = 2.dp)) {
                Text(marker, color = NewTheme.TextSecondary, fontSize = 14.sp, modifier = Modifier.widthIn(min = 20.dp).padding(end = 6.dp))
                Column(Modifier.weight(1f)) { MdBlocks(item.blocks, color, 14.sp, TextUnit.Unspecified, 0.dp) }
            }
        }
    }
}

internal enum class TableAlign { LEFT, CENTER, RIGHT }

@Composable
private fun TableView(block: MdBlock.Table) {
    val measurer = rememberTextMeasurer()
    val density = LocalDensity.current
    val style = TextStyle(fontSize = 13.sp)
    val widths =
        remember(block, measurer, density) {
            val cols = maxOf(block.header.size, block.rows.maxOfOrNull { it.size } ?: 0)
            List(cols) { c ->
                val cells =
                    buildList {
                        block.header.getOrNull(c)?.let(::add)
                        block.rows.forEach { it.getOrNull(c)?.let(::add) }
                    }
                val px = cells.maxOfOrNull { measurer.measure(it, style).size.width } ?: 0
                with(density) { (px.toDp() + 20.dp).coerceIn(72.dp, 360.dp) }
            }
        }
    val shape = RoundedCornerShape(8.dp)
    Column(
        Modifier
            .padding(vertical = 8.dp)
            .horizontalScroll(rememberScrollState())
            .clip(shape)
            .border(1.dp, NewTheme.Divider, shape),
    ) {
        TableRowView(block.header, widths, block.align, true)
        block.rows.forEach { TableRowView(it, widths, block.align, false) }
    }
}

@Composable
private fun TableRowView(
    cells: List<AnnotatedString>,
    widths: List<Dp>,
    align: List<TableAlign>,
    header: Boolean,
) {
    Row(Modifier.height(IntrinsicSize.Min).background(if (header) NewTheme.Raised else Color.Transparent)) {
        widths.forEachIndexed { c, width ->
            val cell = cells.getOrNull(c) ?: AnnotatedString("")
            LinkMenus(cell) { linkModifier, onLayout ->
                Text(
                    cell,
                    inlineContent = rememberInlineContent(cell),
                    color = NewTheme.TextPrimary,
                    fontSize = 13.sp,
                    fontWeight = if (header) FontWeight.SemiBold else null,
                    onTextLayout = onLayout,
                    textAlign =
                        when (align.getOrNull(c)) {
                            TableAlign.CENTER -> TextAlign.Center
                            TableAlign.RIGHT -> TextAlign.End
                            else -> TextAlign.Start
                        },
                    modifier =
                        Modifier
                            .width(
                                width,
                            ).fillMaxHeight()
                            .border(0.5.dp, NewTheme.Divider)
                            .padding(horizontal = 10.dp, vertical = 7.dp)
                            .then(linkModifier),
                )
            }
        }
    }
}

@Composable
private fun CodeBlock(
    language: String,
    code: String,
    cursor: Boolean = false,
    streaming: Boolean = false,
) {
    @Suppress("DEPRECATION")
    val clipboard = LocalClipboardManager.current
    val scope = rememberCoroutineScope()
    var copied by remember(code) { mutableStateOf(false) }
    val capped = remember(code) { code.trimEnd() }
    val normalizedLang = remember(language) { language.trim().lowercase() }
    // While streaming, only the settled lines are re-highlighted — and they
    // are cached, so a new token costs one plain append instead of a full
    // re-shape of the block. The still-growing last line renders plain.
    val highlighted =
        if (streaming) {
            val settledEnd = capped.lastIndexOf('\n') + 1
            val settled = if (settledEnd > 0) capped.substring(0, settledEnd) else ""
            val tail = capped.substring(settledEnd)
            val settledHighlighted = remember(settled, normalizedLang) { highlightCode(settled, normalizedLang) }
            if (settled.isEmpty()) AnnotatedString(tail) else settledHighlighted + AnnotatedString(tail)
        } else {
            remember(capped, normalizedLang) { highlightCode(capped, normalizedLang) }
        }

    Column(Modifier.fillMaxWidth().padding(vertical = 10.dp)) {
        Row(Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            com.console.mobile.ui.components
                .FileLanguageIcon(language, 13)
            Text(
                language.ifBlank {
                    "code"
                },
                color = NewTheme.TextSecondary,
                fontSize = 11.sp,
                fontFamily = ConsoleMonoFamily,
                fontWeight = FontWeight.SemiBold,
                modifier =
                    Modifier
                        .weight(
                            1f,
                        ).padding(start = 6.dp),
            )
            IconButton(onClick = {
                clipboard.setText(AnnotatedString(code))
                copied = true
                scope.launch {
                    delay(1500)
                    copied = false
                }
            }) {
                if (copied) {
                    Icon(
                        TablerIcons.Outline.Check,
                        "Copied",
                        tint = NewTheme.Success,
                    )
                } else {
                    Icon(TablerIcons.Outline.Copy, "Copy code", tint = NewTheme.TextSecondary)
                }
            }
        }
        Text(
            if (cursor) highlighted + AnnotatedString("▍") else highlighted,
            color = NewTheme.TextPrimary,
            fontFamily = ConsoleMonoFamily,
            fontSize = 13.sp,
            lineHeight = 19.sp,
            modifier =
                Modifier
                    .fillMaxWidth()
                    .horizontalScroll(rememberScrollState())
                    .background(NewTheme.Output)
                    .padding(horizontal = 14.dp, vertical = 10.dp),
        )
    }
}

@Immutable
internal sealed interface MdBlock {
    @Immutable data class Code(
        val language: String,
        val code: String,
    ) : MdBlock

    @Immutable data class Image(
        val url: String,
        val alt: String,
    ) : MdBlock

    @Immutable data class Math(
        val expression: String,
        val display: Boolean,
    ) : MdBlock

    @Immutable data class Heading(
        val level: Int,
        val text: AnnotatedString,
    ) : MdBlock

    @Immutable data class Quote(
        val blocks: List<MdBlock>,
    ) : MdBlock

    data object Rule : MdBlock

    @Immutable data class ListBlock(
        val ordered: Boolean,
        val start: Int,
        val items: List<MdListItem>,
    ) : MdBlock

    @Immutable data class Paragraph(
        val text: AnnotatedString,
    ) : MdBlock

    @Immutable data class Table(
        val header: List<AnnotatedString>,
        val rows: List<List<AnnotatedString>>,
        val align: List<TableAlign>,
    ) : MdBlock
}

@Immutable internal data class MdListItem(
    val checked: Boolean?,
    val blocks: List<MdBlock>,
)

@Suppress("DEPRECATION")
private val PARSER = MarkdownParser(GFMFlavourDescriptor())
private val ATX_LEVELS =
    mapOf(
        MarkdownElementTypes.ATX_1 to 1,
        MarkdownElementTypes.ATX_2 to 2,
        MarkdownElementTypes.ATX_3 to 3,
        MarkdownElementTypes.ATX_4 to 4,
        MarkdownElementTypes.ATX_5 to 5,
        MarkdownElementTypes.ATX_6 to 6,
    )

/** Avoids reparsing settled blocks on every streamed token. */
private class StreamingMarkdownParser {
    private var source = ""
    private var blocks: List<MdBlock> = emptyList()
    private var renderedStreaming = false
    private var prefixBoundary = 0
    private var prefixBlocks: List<MdBlock> = emptyList()

    private var titleVersion = 0
    private var fileStatusVersionSeen = 0

    fun update(
        next: String,
        streaming: Boolean,
        titles: Int,
        fileStatusVersion: Int,
    ): List<MdBlock> {
        if (titles != titleVersion || fileStatusVersion != fileStatusVersionSeen) {
            titleVersion = titles
            fileStatusVersionSeen = fileStatusVersion
            source = ""
            prefixBoundary = 0
            prefixBlocks = emptyList()
        }
        if (next == source && streaming == renderedStreaming) return blocks
        if (next == source && !streaming && renderedStreaming) {
            blocks = parseBlocks(next)
            renderedStreaming = false
            return blocks
        }
        val appendOnly = streaming && next.startsWith(source) && !hasLinkDefinition(next)
        if (!appendOnly || source.isEmpty()) {
            source = next
            prefixBoundary = 0
            prefixBlocks = emptyList()
            blocks = parseBlocks(next)
            renderedStreaming = streaming
            return blocks
        }
        // Markdown block structure can only change in the final block while a
        // response is appended. Preserve the settled prefix and parse its tail.
        val boundary = source.lastIndexOf("\n\n").let { if (it < 0) 0 else it + 2 }
        if (boundary != prefixBoundary) {
            prefixBlocks = if (boundary == 0) emptyList() else parseBlocks(source.substring(0, boundary))
            prefixBoundary = boundary
        }
        val prefix = prefixBlocks
        source = next
        // Parse a synthetic, closed display tail so emphasis and links do not
        // flicker while their closing characters are still arriving. The
        // canonical source remains untouched and is reparsed when streaming
        // ends or when a non-append update arrives.
        val tailSource = next.substring(boundary)
        val displayTail = if (streaming) SharedNative.mendMarkdown(tailSource) ?: tailSource else tailSource
        val tail = parseBlocks(displayTail)
        blocks = prefix + tail
        renderedStreaming = streaming
        return blocks
    }
}

internal fun parseBlocks(src: String): List<MdBlock> {
    val root = PARSER.buildMarkdownTreeFromString(src as CharSequence)
    val refs =
        root.children.filter { it.type == MarkdownElementTypes.LINK_DEFINITION }.associate {
            definitionKey(it, src) to
                definitionUrl(it, src)
        }
    return blocksOf(root.children, src, refs)
}

private fun ASTNode.text(src: String): String = src.substring(startOffset, endOffset)

private fun blocksOf(
    nodes: List<ASTNode>,
    src: String,
    refs: Map<String, String>,
): List<MdBlock> {
    val out = ArrayList<MdBlock>(nodes.size)
    for (n in nodes) {
        when (n.type) {
            MarkdownElementTypes.PARAGRAPH -> {
                val math = n.children.firstOrNull { it.type == GFMElementTypes.BLOCK_MATH }
                if (math != null) {
                    out += MdBlock.Math(math.text(src).removeSurrounding("$$").trim(), true)
                } else {
                    val images = n.children.filter { it.type == MarkdownElementTypes.IMAGE }
                    if (images.isEmpty()) {
                        val text = inlineOf(n.children, src, refs)
                        if (text.text.isNotBlank()) out += MdBlock.Paragraph(text)
                    } else {
                        // Split image nodes out so the URL is actually loaded and
                        // displayed instead of being reduced to its alt text.
                        var cursor = n.startOffset
                        for (image in images) {
                            val before = src.substring(cursor, image.startOffset)
                            if (before.isNotBlank()) {
                                out +=
                                    MdBlock.Paragraph(
                                        inlineOf(
                                            PARSER.buildMarkdownTreeFromString(before as CharSequence).children.flatMap { it.children },
                                            before,
                                            refs,
                                        ),
                                    )
                            }
                            imageInfo(image, src, refs)?.let { out += MdBlock.Image(it.first, it.second) }
                            cursor = image.endOffset
                        }
                        val after = src.substring(cursor, n.endOffset)
                        if (after.isNotBlank()) {
                            out +=
                                MdBlock.Paragraph(
                                    inlineOf(
                                        PARSER.buildMarkdownTreeFromString(after as CharSequence).children.flatMap { it.children },
                                        after,
                                        refs,
                                    ),
                                )
                        }
                    }
                }
            }

            MarkdownElementTypes.ATX_1, MarkdownElementTypes.ATX_2, MarkdownElementTypes.ATX_3,
            MarkdownElementTypes.ATX_4, MarkdownElementTypes.ATX_5, MarkdownElementTypes.ATX_6,
            -> {
                headingBlock(n, MarkdownTokenTypes.ATX_CONTENT, ATX_LEVELS.getValue(n.type), src, refs)?.let { out += it }
            }

            MarkdownElementTypes.SETEXT_1 -> {
                headingBlock(n, MarkdownTokenTypes.SETEXT_CONTENT, 1, src, refs)?.let { out += it }
            }

            MarkdownElementTypes.SETEXT_2 -> {
                headingBlock(n, MarkdownTokenTypes.SETEXT_CONTENT, 2, src, refs)?.let { out += it }
            }

            MarkdownElementTypes.CODE_FENCE -> {
                out += fenceBlock(n, src)
            }

            MarkdownElementTypes.CODE_BLOCK -> {
                out += indentedCodeBlock(n, src)
            }

            MarkdownElementTypes.BLOCK_QUOTE -> {
                out += MdBlock.Quote(blocksOf(n.children, src, refs))
            }

            MarkdownElementTypes.UNORDERED_LIST, MarkdownElementTypes.ORDERED_LIST -> {
                out += listBlock(n, src, refs)
            }

            MarkdownTokenTypes.HORIZONTAL_RULE -> {
                out += MdBlock.Rule
            }

            GFMElementTypes.TABLE -> {
                out += tableBlock(n, src, refs)
            }

            MarkdownElementTypes.HTML_BLOCK -> {
                val clean = cleanHtml(n.text(src)).trim()
                if (clean.isNotEmpty()) out += MdBlock.Paragraph(AnnotatedString(clean))
            }
        }
    }
    return out
}

private fun headingBlock(
    n: ASTNode,
    contentType: IElementType,
    level: Int,
    src: String,
    refs: Map<String, String>,
): MdBlock? {
    val content = n.children.firstOrNull { it.type == contentType } ?: return null
    return MdBlock.Heading(level.coerceIn(1, 6), inlineOf(content.children, src, refs))
}

private fun fenceBlock(
    n: ASTNode,
    src: String,
): MdBlock.Code {
    var lang = ""
    var indent = 0
    var openerEolSeen = false
    val sb = StringBuilder()
    for (c in n.children) {
        when (c.type) {
            MarkdownTokenTypes.CODE_FENCE_START -> {
                val t = c.text(src)
                indent = t.length - t.trimStart().length
            }

            MarkdownTokenTypes.FENCE_LANG -> {
                lang = c.text(src).trim().substringBefore(' ')
            }

            MarkdownTokenTypes.EOL -> {
                if (openerEolSeen) sb.append('\n') else openerEolSeen = true
            }

            MarkdownTokenTypes.CODE_FENCE_CONTENT -> {
                sb.append(stripIndent(c.text(src), indent))
            }
        }
    }
    return MdBlock.Code(lang, sb.toString())
}

private fun indentedCodeBlock(
    n: ASTNode,
    src: String,
): MdBlock.Code =
    MdBlock.Code(
        "",
        buildString {
            n.children.forEach {
                when (it.type) {
                    MarkdownTokenTypes.CODE_LINE -> append(stripIndent(it.text(src), 4))
                    MarkdownTokenTypes.EOL -> append('\n')
                }
            }
        },
    )

private fun stripIndent(
    line: String,
    n: Int,
): String {
    var count = 0
    while (count < n && count < line.length && line[count] == ' ') count++
    return line.substring(count)
}

private fun listBlock(
    n: ASTNode,
    src: String,
    refs: Map<String, String>,
): MdBlock.ListBlock {
    val ordered = n.type == MarkdownElementTypes.ORDERED_LIST
    var start = 1
    val items = ArrayList<MdListItem>()
    for (item in n.children) {
        if (item.type != MarkdownElementTypes.LIST_ITEM) continue
        if (ordered &&
            items.isEmpty()
        ) {
            start =
                item.children
                    .firstOrNull { it.type == MarkdownTokenTypes.LIST_NUMBER }
                    ?.text(src)
                    ?.filter(Char::isDigit)
                    ?.toIntOrNull()
                    ?: 1
        }
        val box = item.children.firstOrNull { it.type == GFMTokenTypes.CHECK_BOX }
        items += MdListItem(box?.text(src)?.contains('x', true), blocksOf(item.children, src, refs))
    }
    return MdBlock.ListBlock(ordered, start, items)
}

private fun tableBlock(
    n: ASTNode,
    src: String,
    refs: Map<String, String>,
): MdBlock.Table {
    var header = emptyList<AnnotatedString>()
    val rows = ArrayList<List<AnnotatedString>>()
    var align = emptyList<TableAlign>()
    for (c in n.children) {
        when (c.type) {
            GFMElementTypes.HEADER -> {
                header = tableCells(c, src, refs)
                align =
                    c.children
                        .firstOrNull { it.type == GFMTokenTypes.TABLE_SEPARATOR }
                        ?.text(src)
                        ?.let(::parseAlignments)
                        .orEmpty()
            }

            GFMElementTypes.ROW -> {
                rows += tableCells(c, src, refs)
            }
        }
    }
    return MdBlock.Table(header, rows, align)
}

private fun tableCells(
    row: ASTNode,
    src: String,
    refs: Map<String, String>,
): List<AnnotatedString> =
    row.children
        .filter {
            it.type ==
                GFMTokenTypes.CELL
        }.map { inlineOf(it.children, src, refs) }

private fun parseAlignments(separator: String): List<TableAlign> =
    separator.trim().trim('|').split('|').map {
        val s = it.trim()
        when {
            s.startsWith(":") && s.endsWith(":") -> TableAlign.CENTER
            s.endsWith(":") -> TableAlign.RIGHT
            else -> TableAlign.LEFT
        }
    }

private val CODE_SPAN =
    SpanStyle(color = NewTheme.CodeText, fontFamily = ConsoleMonoFamily, fontSize = 13.sp, background = NewTheme.CodeWash)
private val CODE_MUTED_SPAN = CODE_SPAN.copy(color = NewTheme.TextMuted)
private val MUTED_SPAN = SpanStyle(color = NewTheme.TextMuted)
private val BOLD_SPAN = SpanStyle(fontWeight = FontWeight.Bold, color = NewTheme.TextPrimary)
private val STRIKE_SPAN = SpanStyle(textDecoration = TextDecoration.LineThrough)
private val ITALIC_SPAN = SpanStyle(fontStyle = FontStyle.Italic)
private val LINK_STYLES = TextLinkStyles(style = SpanStyle(color = NewTheme.Link))

private fun inlineOf(
    nodes: List<ASTNode>,
    src: String,
    refs: Map<String, String>,
): AnnotatedString =
    buildAnnotatedString {
        appendInline(trimEdges(nodes), src, refs, false)
    }

private fun trimEdges(nodes: List<ASTNode>): List<ASTNode> {
    fun blank(node: ASTNode) = node.type == MarkdownTokenTypes.WHITE_SPACE || node.type == MarkdownTokenTypes.EOL
    var start = 0
    var end = nodes.size
    while (start < end && blank(nodes[start])) start++
    while (end > start && blank(nodes[end - 1])) end--
    return nodes.subList(start, end)
}

private inline fun AnnotatedString.Builder.styled(
    style: SpanStyle,
    block: () -> Unit,
) {
    pushStyle(style)
    block()
    pop()
}

private inline fun AnnotatedString.Builder.link(
    url: String,
    block: () -> Unit,
) {
    if (url.isBlank()) {
        block()
        return
    }
    // File paths get their file-type icon and open in the Files tab only when
    // the target exists. Web links get the site favicon.
    val host = faviconHostOrNull(url)
    val path = if (host == null) fileLinkTarget(url)?.let { withLineSuffix(it, url) } else null
    when {
        host != null -> {
            appendIcon("favicon", host)
            pushLink(LinkAnnotation.Url(url, LINK_STYLES))
            block()
            pop()
        }

        path != null && FileLinkStatus.isFound(path) -> {
            appendIcon("file", stripLineSuffix(path))
            pushLink(LinkAnnotation.Url(FILE_LINK_PREFIX + path, LINK_STYLES))
            block()
            pop()
        }

        path != null -> {
            styled(MUTED_SPAN) { block() }
        }

        else -> {
            pushLink(LinkAnnotation.Url(url, LINK_STYLES))
            block()
            pop()
        }
    }
}

private fun withoutMarkers(nodes: List<ASTNode>): List<ASTNode> =
    nodes.filter {
        it.type != MarkdownTokenTypes.EMPH &&
            it.type != GFMTokenTypes.TILDE
    }

private fun AnnotatedString.Builder.appendInline(
    nodes: List<ASTNode>,
    src: String,
    refs: Map<String, String>,
    linked: Boolean,
) {
    for (n in nodes) {
        when (n.type) {
            MarkdownTokenTypes.WHITE_SPACE -> {
                append(src, n.startOffset, n.endOffset)
            }

            MarkdownTokenTypes.EOL -> {
                append('\n')
            }

            MarkdownTokenTypes.TEXT -> {
                if (linked) {
                    appendUnescaped(
                        src,
                        n.startOffset,
                        n.endOffset,
                    )
                } else {
                    appendLinkifiedText(src, n.startOffset, n.endOffset)
                }
            }

            MarkdownTokenTypes.HARD_LINE_BREAK -> {
                Unit
            }

            MarkdownTokenTypes.BLOCK_QUOTE -> {
                Unit
            }

            MarkdownElementTypes.EMPH -> {
                styled(ITALIC_SPAN) { appendInline(withoutMarkers(n.children), src, refs, linked) }
            }

            MarkdownElementTypes.STRONG -> {
                styled(BOLD_SPAN) { appendInline(withoutMarkers(n.children), src, refs, linked) }
            }

            GFMElementTypes.STRIKETHROUGH -> {
                styled(STRIKE_SPAN) { appendInline(withoutMarkers(n.children), src, refs, linked) }
            }

            MarkdownElementTypes.CODE_SPAN -> {
                val code = n.children.filter { it.type != MarkdownTokenTypes.BACKTICK }
                val codeText = code.joinToString("") { it.text(src) }
                val path = if (linked) null else filePathOrNull(codeText)?.let { withLineSuffix(it, codeText) }
                if (path == null || !FileLinkStatus.isFound(path)) {
                    styled(if (path == null) CODE_SPAN else CODE_MUTED_SPAN) {
                        code.forEach { append(src, it.startOffset, it.endOffset) }
                    }
                } else {
                    // A path in backticks: icon, then a tappable code chip that opens the file.
                    appendIcon("file", stripLineSuffix(path))
                    pushLink(LinkAnnotation.Url(FILE_LINK_PREFIX + path, LINK_STYLES))
                    styled(CODE_SPAN) { code.forEach { append(src, it.startOffset, it.endOffset) } }
                    pop()
                }
            }

            MarkdownElementTypes.INLINE_LINK -> {
                appendInlineLink(this, n, src, refs, linked)
            }

            MarkdownElementTypes.FULL_REFERENCE_LINK, MarkdownElementTypes.SHORT_REFERENCE_LINK -> {
                appendReferenceLink(
                    this,
                    n,
                    src,
                    refs,
                    linked,
                )
            }

            MarkdownElementTypes.IMAGE -> {
                imageInfo(n, src, refs)?.second?.let(::append)
            }

            MarkdownElementTypes.AUTOLINK -> {
                val url = src.substring(n.startOffset + 1, n.endOffset - 1)
                if (linked) {
                    append(url)
                } else {
                    link(url) {
                        append(
                            PageTitles.get(url) ?: url,
                        )
                    }
                }
            }

            GFMTokenTypes.GFM_AUTOLINK -> {
                val shown = n.text(src)
                val target = if (shown.startsWith("www.")) "https://$shown" else shown
                link(target) {
                    append(
                        PageTitles.get(target) ?: shown,
                    )
                }
            }

            GFMElementTypes.INLINE_MATH -> {
                val expression = n.text(src).removeSurrounding("$").trim()
                appendInlineContent(expression, " ")
                addStringAnnotation(TAG_LATEX, expression, length - 1, length)
            }

            else -> {
                if (n.children.isEmpty()) append(formatMath(cleanHtml(n.text(src)))) else appendInline(n.children, src, refs, linked)
            }
        }
    }
}

private fun appendReferenceLink(
    builder: AnnotatedString.Builder,
    n: ASTNode,
    src: String,
    refs: Map<String, String>,
    linked: Boolean,
) {
    val label =
        n.children.firstOrNull { it.type == MarkdownElementTypes.LINK_TEXT }
            ?: n.children.firstOrNull { it.type == MarkdownElementTypes.LINK_LABEL }
    val keyNode = n.children.firstOrNull { it.type == MarkdownElementTypes.LINK_LABEL }
    val key =
        keyNode
            ?.text(src)
            ?.trim()
            ?.removeSurrounding("[")
            ?.removeSuffix("]")
            ?.ifBlank {
                label
                    ?.text(src)
                    ?.trim()
                    ?.removeSurrounding("[")
                    ?.removeSuffix("]")
            }?.lowercase()
            .orEmpty()
    val labelNodes =
        label
            ?.children
            ?.filterNot { it.type == MarkdownTokenTypes.LBRACKET || it.type == MarkdownTokenTypes.RBRACKET }
            .orEmpty()
    val url = refs[key].orEmpty()
    if (linked) {
        builder.appendInline(
            labelNodes,
            src,
            refs,
            true,
        )
    } else {
        builder.link(url) { builder.appendInline(labelNodes, src, refs, true) }
    }
}

private fun appendInlineLink(
    builder: AnnotatedString.Builder,
    n: ASTNode,
    src: String,
    refs: Map<String, String>,
    linked: Boolean,
) {
    val label = n.children.firstOrNull { it.type == MarkdownElementTypes.LINK_TEXT }
    val dest = n.children.firstOrNull { it.type == MarkdownElementTypes.LINK_DESTINATION }
    val url = dest?.text(src)?.trim()?.removeSurrounding("<", ">") ?: ""
    val inner = label?.children?.filterNot { it.type == MarkdownTokenTypes.LBRACKET || it.type == MarkdownTokenTypes.RBRACKET }.orEmpty()
    if (linked) {
        builder.appendInline(inner, src, refs, true)
    } else {
        val labelText = inner.joinToString("") { it.text(src) }.trim()
        val isBare =
            labelText == url ||
                labelText == url.trimEnd('/') ||
                labelText == url.removePrefix("https://").removePrefix("http://").trimEnd('/')
        val title = if (isBare) PageTitles.get(url) else null
        builder.link(url) {
            if (title != null) builder.append(title) else builder.appendInline(inner, src, refs, true)
        }
    }
}

private fun imageInfo(
    n: ASTNode,
    src: String,
    refs: Map<String, String>,
): Pair<String, String>? {
    val inner =
        n.children.firstOrNull { it.type == MarkdownElementTypes.INLINE_LINK || it.type == MarkdownElementTypes.FULL_REFERENCE_LINK } ?: n
    val label = inner.children.firstOrNull { it.type == MarkdownElementTypes.LINK_TEXT }
    val alt =
        label
            ?.text(src)
            ?.removeSurrounding("[")
            ?.removeSuffix("]")
            .orEmpty()
    val dest =
        inner.children
            .firstOrNull { it.type == MarkdownElementTypes.LINK_DESTINATION }
            ?.text(
                src,
            )?.trim()
            ?.removeSurrounding("<", ">")
    if (dest != null) return dest to alt
    val key =
        inner.children
            .firstOrNull {
                it.type == MarkdownElementTypes.LINK_LABEL
            }?.text(src)
            ?.trim()
            ?.removeSurrounding("[")
            ?.removeSuffix("]")
            ?.lowercase()
    return key?.let { refs[it] }?.let { it to alt }
}

private fun definitionKey(
    n: ASTNode,
    src: String,
): String =
    n.children
        .firstOrNull {
            it.type == MarkdownElementTypes.LINK_LABEL
        }?.text(src)
        ?.trim()
        ?.removeSurrounding("[")
        ?.removeSuffix("]")
        ?.lowercase()
        .orEmpty()

private fun definitionUrl(
    n: ASTNode,
    src: String,
): String =
    n.children
        .firstOrNull { it.type == MarkdownElementTypes.LINK_DESTINATION }
        ?.text(src)
        ?.trim()
        ?.removeSurrounding("<", ">") ?: ""

private fun cleanHtml(text: String): String =
    text
        .replace(Regex("(?i)<br\\s*/?>"), "\n")
        .replace(Regex("(?s)<[^>]*>"), "")
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")

private fun formatMath(text: String): String {
    var out = text
    listOf(
        "\\rightarrow" to "→",
        "\\leftarrow" to "←",
        "\\Rightarrow" to "⇒",
        "\\Leftarrow" to "⇐",
        "\\leftrightarrow" to "↔",
        "\\to" to "→",
        "\\leq" to "≤",
        "\\geq" to "≥",
        "\\neq" to "≠",
        "\\approx" to "≈",
        "\\times" to "×",
        "\\cdot" to "·",
        "\\pm" to "±",
        "\\dots" to "…",
        "\\infty" to "∞",
    ).forEach { (from, to) -> out = out.replace(from, to) }
    return out
}

private val BARE_WEB_URL_REGEX = Regex("(?:https?|wss?)://[^\\s<>\"`]+")

private fun trimmedBareUrl(raw: String): String {
    var end = raw.length
    var parens = raw.count { it == '(' } - raw.count { it == ')' }
    var brackets = raw.count { it == '[' } - raw.count { it == ']' }
    var braces = raw.count { it == '{' } - raw.count { it == '}' }
    while (end > 0) {
        val last = raw[end - 1]
        val shouldTrim =
            when (last) {
                '.', ',', ':', ';', '?', '!', '\'', '"' -> {
                    true
                }

                ')' -> {
                    if (parens < 0) {
                        parens++
                        true
                    } else {
                        false
                    }
                }

                ']' -> {
                    if (brackets < 0) {
                        brackets++
                        true
                    } else {
                        false
                    }
                }

                '}' -> {
                    if (braces < 0) {
                        braces++
                        true
                    } else {
                        false
                    }
                }

                else -> {
                    false
                }
            }
        if (!shouldTrim) break
        end--
    }
    return raw.substring(0, end)
}

private fun AnnotatedString.Builder.appendLinkifiedText(
    src: String,
    start: Int,
    end: Int,
) {
    val slice = src.substring(start, end)
    var cursor = start
    for (match in BARE_WEB_URL_REGEX.findAll(slice)) {
        val raw = match.value
        val trimmed = trimmedBareUrl(raw)
        val rest =
            when {
                trimmed.startsWith("https://", ignoreCase = true) -> trimmed.substring(8)
                trimmed.startsWith("http://", ignoreCase = true) -> trimmed.substring(7)
                trimmed.startsWith("wss://", ignoreCase = true) -> trimmed.substring(6)
                trimmed.startsWith("ws://", ignoreCase = true) -> trimmed.substring(5)
                else -> ""
            }
        if (rest.isEmpty()) continue

        val matchStart = start + match.range.first
        val matchEnd = matchStart + trimmed.length
        val rawEnd = start + match.range.last + 1

        if (matchStart > cursor) {
            appendFileLinkified(src, cursor, matchStart)
        }
        link(trimmed) {
            append(PageTitles.get(trimmed) ?: trimmed)
        }
        if (rawEnd > matchEnd) {
            append(src, matchEnd, rawEnd)
        }
        cursor = rawEnd
    }
    if (cursor < end) {
        appendFileLinkified(src, cursor, end)
    }
}

/** Plain text between web URLs: `file://` URLs and bare paths become file links, as on desktop. */
private fun AnnotatedString.Builder.appendFileLinkified(
    src: String,
    start: Int,
    end: Int,
) {
    val text = src.substring(start, end)
    var cursor = 0

    fun filePath(
        target: String,
        shown: String,
    ) {
        if (!FileLinkStatus.isFound(target)) {
            styled(CODE_MUTED_SPAN) { append(shown) }
            return
        }
        appendIcon("file", stripLineSuffix(target))
        pushLink(LinkAnnotation.Url(FILE_LINK_PREFIX + target, LINK_STYLES))
        styled(CODE_SPAN) { append(shown) }
        pop()
    }
    for (m in BARE_FILE_URL_REGEX.findAll(text)) {
        val shown = trimmedBareUrl(m.value)
        val target = fileLinkTarget(shown)?.let { withLineSuffix(it, shown) }
        if (shown.isEmpty() || target == null || m.range.first < cursor) continue
        appendFilePaths(text, cursor, m.range.first, ::filePath)
        filePath(target, shown)
        cursor = m.range.first + shown.length
    }
    appendFilePaths(text, cursor, text.length, ::filePath)
}

private fun AnnotatedString.Builder.appendFilePaths(
    text: String,
    from: Int,
    to: Int,
    filePath: (String, String) -> Unit,
) {
    if (from >= to) return
    val seg = text.substring(from, to)
    var cursor = 0
    for (m in BARE_FILE_PATH_REGEX.findAll(seg)) {
        if (!isBareFilePathMatch(seg, m.range.first, m.value)) continue
        if (m.range.first > cursor) appendUnescaped(seg, cursor, m.range.first)
        filePath(m.value, m.value)
        cursor = m.range.last + 1
    }
    if (cursor < seg.length) appendUnescaped(seg, cursor, seg.length)
}

private fun AnnotatedString.Builder.appendUnescaped(
    src: String,
    start: Int,
    end: Int,
) {
    var run = start
    var i = start
    while (i <
        end
    ) {
        if (src[i] == '\\' &&
            i + 1 < end &&
            isAsciiPunctuation(src[i + 1])
        ) {
            append(src, run, i)
            append(src[i + 1])
            i += 2
            run = i
        } else {
            i++
        }
    }
    append(src, run, end)
}

private fun isAsciiPunctuation(c: Char): Boolean = c in '!'..'/' || c in ':'..'@' || c in '['..'`' || c in '{'..'~'

private fun hasLinkDefinition(text: String): Boolean = text.contains("]:") && text.lineSequence().any { it.trimStart().startsWith("[") && it.contains("]:") }

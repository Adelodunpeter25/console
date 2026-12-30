package com.console.mobile.ui.code

import android.os.Bundle
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import com.console.mobile.ui.theme.ConsoleColors
import com.console.mobile.ui.theme.ConsoleDimens
import com.console.mobile.ui.theme.NewTheme
import io.github.rosemoe.sora.lang.EmptyLanguage
import io.github.rosemoe.sora.lang.Language
import io.github.rosemoe.sora.lang.analysis.AnalyzeManager
import io.github.rosemoe.sora.lang.analysis.SimpleAnalyzeManager
import io.github.rosemoe.sora.lang.completion.CompletionCancelledException
import io.github.rosemoe.sora.lang.completion.CompletionPublisher
import io.github.rosemoe.sora.lang.format.Formatter
import io.github.rosemoe.sora.lang.smartEnter.NewlineHandler
import io.github.rosemoe.sora.lang.styling.MappedSpans
import io.github.rosemoe.sora.lang.styling.Styles
import io.github.rosemoe.sora.lang.styling.TextStyle
import io.github.rosemoe.sora.lang.styling.color.ConstColor
import io.github.rosemoe.sora.lang.styling.line.LineBackground
import io.github.rosemoe.sora.text.CharPosition
import io.github.rosemoe.sora.text.ContentReference
import io.github.rosemoe.sora.widget.CodeEditor
import io.github.rosemoe.sora.widget.SymbolPairMatch
import androidx.core.view.doOnLayout
import io.github.rosemoe.sora.widget.schemes.EditorColorScheme

/**
 * Centralized read-only code viewer (Sora Editor).
 * Virtualized — safe for 2k+ line files. Transparent background so code
 * sits directly on the screen (no boxed card). Used by the file viewer,
 * chat code blocks and the diff viewer.
 */
class ConsoleColorScheme(
    gutter: androidx.compose.ui.graphics.Color = NewTheme.Background,
) : EditorColorScheme() {
    init {
        applyDefault()
        val s = ConsoleColors.Syntax
        setColor(WHOLE_BACKGROUND, 0x00000000)
        setColor(TEXT_NORMAL, s.Plain.toArgb())
        setColor(COMMENT, s.Comment.toArgb())
        setColor(KEYWORD, s.Keyword.toArgb())
        setColor(LITERAL, s.String.toArgb())
        setColor(OPERATOR, s.Number.toArgb())
        setColor(FUNCTION_NAME, s.Builtin.toArgb())
        setColor(IDENTIFIER_NAME, s.ClassName.toArgb())
        setColor(IDENTIFIER_VAR, s.Plain.toArgb())
        setColor(ANNOTATION, s.Number.toArgb())
        setColor(LINE_NUMBER, NewTheme.TextMuted.copy(alpha = 0.6f).toArgb())
        // Opaque gutter so horizontally-scrolled code slides behind it instead
        // of bleeding through the pinned line numbers. LINE_NUMBER_PANEL is
        // what 0.21.1 paints for the pinned gutter; BACKGROUND covers the rest.
        // Both match the screen so it still looks uniform.
        setColor(LINE_NUMBER_BACKGROUND, gutter.toArgb())
        setColor(LINE_NUMBER_PANEL, gutter.toArgb())
        setColor(LINE_NUMBER_PANEL_TEXT, NewTheme.TextMuted.copy(alpha = 0.6f).toArgb())
        setColor(LINE_NUMBER_CURRENT, NewTheme.TextSecondary.toArgb())
        setColor(LINE_DIVIDER, NewTheme.Divider.toArgb())
        setColor(CURRENT_LINE, 0x00000000)
        setColor(SELECTED_TEXT_BACKGROUND, NewTheme.TextSecondary.copy(alpha = 0.25f).toArgb())
        setColor(SCROLL_BAR_THUMB, NewTheme.TextMuted.copy(alpha = 0.4f).toArgb())
        setColor(SCROLL_BAR_TRACK, 0x00000000)
        setColor(BLOCK_LINE, NewTheme.Divider.toArgb())
        setColor(BLOCK_LINE_CURRENT, NewTheme.Divider.toArgb())
    }

    override fun isDark(): Boolean = true
}

private fun soraColorId(
    token: String,
    line: String,
    matchEnd: Int,
): Int {
    if (token.startsWith("//") || token.startsWith("#") || token.startsWith("/*")) {
        return EditorColorScheme.COMMENT
    }
    if (token.startsWith("\"") || token.startsWith("'") || token.startsWith("`")) {
        return EditorColorScheme.LITERAL
    }
    if (token.firstOrNull()?.isDigit() == true) {
        return EditorColorScheme.OPERATOR
    }
    if (CODE_KEYWORDS.contains(token)) {
        return EditorColorScheme.KEYWORD
    }
    if (token.firstOrNull()?.isUpperCase() == true) {
        return EditorColorScheme.IDENTIFIER_NAME
    }
    var j = matchEnd
    while (j < line.length && line[j].isWhitespace()) j++
    if (j < line.length && line[j] == '(') {
        return EditorColorScheme.FUNCTION_NAME
    }
    return EditorColorScheme.TEXT_NORMAL
}

class ConsoleAnalyzeManager(
    private val language: String,
    private val addLines: Set<Int>,
    private val removeLines: Set<Int>,
) : SimpleAnalyzeManager<Any?>() {
    override fun analyze(
        text: StringBuilder,
        delegate: Delegate<Any?>,
    ): Styles {
        val builder = MappedSpans.Builder()
        val raw = text.toString()
        val lines = raw.split("\n")
        if (isHighlightableLanguage(language)) {
            lines.forEachIndexed { index, line ->
                if (index % 200 == 0 && delegate.isCancelled) return@forEachIndexed
                // TOML/INI section header: whole line in type color.
                if (language in SECTION_LANGUAGES &&
                    line.trim().startsWith("[") &&
                    line.trim().endsWith("]")
                ) {
                    builder.addIfNeeded(index, 0, TextStyle.makeStyle(EditorColorScheme.IDENTIFIER_NAME))
                    return@forEachIndexed
                }
                var cursor = 0
                if (language in KEY_LANGUAGES) {
                    val keyMatch = KEY_LINE_REGEX.find(line)
                    if (keyMatch != null) {
                        val keyStart = keyMatch.groupValues[1].length
                        builder.addIfNeeded(index, keyStart, TextStyle.makeStyle(EditorColorScheme.FUNCTION_NAME))
                        builder.addIfNeeded(
                            index,
                            keyStart + keyMatch.groupValues[2].length,
                            TextStyle.makeStyle(EditorColorScheme.TEXT_NORMAL),
                        )
                        cursor = keyMatch.range.last + 1
                    }
                }
                CODE_TOKEN_REGEX.findAll(line, startIndex = cursor).forEach { m ->
                    val id = soraColorId(m.value, line, m.range.last + 1)
                    if (id != EditorColorScheme.TEXT_NORMAL) {
                        builder.addIfNeeded(index, m.range.first, TextStyle.makeStyle(id))
                    }
                }
            }
        }
        builder.determine(lines.size)
        builder.addNormalIfNull()
        val styles = Styles(builder.build())
        addLines.forEach { styles.addLineStyle(LineBackground(it, ConstColor(ConsoleColors.Syntax.DiffAddedBg.toArgb()))) }
        removeLines.forEach { styles.addLineStyle(LineBackground(it, ConstColor(ConsoleColors.Syntax.DiffRemovedBg.toArgb()))) }
        return styles
    }
}

class ConsoleLanguage(
    private val language: String = "",
    private val addLines: Set<Int> = emptySet(),
    private val removeLines: Set<Int> = emptySet(),
) : Language {
    private val manager = ConsoleAnalyzeManager(language, addLines, removeLines)
    private val emptyFallback = EmptyLanguage()

    override fun getAnalyzeManager(): AnalyzeManager = manager

    override fun getInterruptionLevel(): Int = Language.INTERRUPTION_LEVEL_NONE

    @Throws(CompletionCancelledException::class)
    override fun requireAutoComplete(
        content: ContentReference,
        position: CharPosition,
        publisher: CompletionPublisher,
        extraArguments: Bundle,
    ) {
    }

    override fun getIndentAdvance(
        content: ContentReference,
        line: Int,
        column: Int,
    ): Int = 0

    override fun useTab(): Boolean = false

    override fun getFormatter(): Formatter = emptyFallback.formatter

    override fun getSymbolPairs(): SymbolPairMatch = EmptyLanguage.EMPTY_SYMBOL_PAIRS

    override fun getNewlineHandlers(): Array<NewlineHandler> = emptyArray()

    override fun destroy() {
        manager.destroy()
    }
}

private data class PendingLineJump(val textHash: Int, val line: Int)

/**
 * Jump once per (text, line): `update` runs on every recomposition and must not fight the user's
 * scrolling. The jump waits for the editor's first layout with the new text in place - issuing
 * it pre-layout computes the scroll against a zero-height viewport and lands at the top, and
 * Sora's own pending-jump handling (nested-scroll-8+) replays it on size change when the jump
 * was requested pre-layout. The tag is only consumed once the jump has actually been issued
 * post-layout, so a lost first attempt can still be retried by a later recomposition.
 */
private fun scrollToLine(
    editor: CodeEditor,
    code: String,
    line: Int?,
) {
    if (line == null) return
    val jump = PendingLineJump(code.hashCode(), line)
    if (editor.tag == jump) return
    val target = (line - 1).coerceIn(0, (editor.lineCount - 1).coerceAtLeast(0))
    if (editor.height > 0) {
        editor.tag = jump
        editor.jumpToLine(target)
    } else {
        editor.doOnLayout {
            if (editor.tag != jump && editor.lineCount > 0) {
                editor.tag = jump
                editor.jumpToLine(target.coerceIn(0, editor.lineCount - 1))
            }
        }
    }
}

@Composable
fun CodeViewer(
    code: String,
    language: String = "",
    modifier: Modifier = Modifier,
    showLineNumbers: Boolean = true,
    fontSizeSp: Float = ConsoleDimens.CODE_FONT_SIZE_SP,
    addLines: Set<Int> = emptySet(),
    removeLines: Set<Int> = emptySet(),
    /** What the viewer sits on, so the pinned line-number gutter blends in. */
    gutterColor: androidx.compose.ui.graphics.Color = NewTheme.Background,
    /** 1-based line to scroll to once the text is in. */
    jumpToLine: Int? = null,
    /** Space the text scrolls under, e.g. a translucent header; the view itself still fills its bounds. */
    contentPaddingTop: androidx.compose.ui.unit.Dp = 0.dp,
) {
    val topPx = with(androidx.compose.ui.platform.LocalDensity.current) { contentPaddingTop.roundToPx() }
    val colorScheme = remember(gutterColor) { ConsoleColorScheme(gutterColor) }
    val soraLanguage =
        remember(language, addLines, removeLines) {
            ConsoleLanguage(language, addLines, removeLines)
        }
    val typeface = rememberJetBrainsMonoTypeface()
    AndroidView(
        modifier = modifier,
        factory = { ctx ->
            CodeEditor(ctx).apply {
                setColorScheme(colorScheme)
                setEditorLanguage(soraLanguage)
                typefaceText = typeface
                typefaceLineNumber = typeface
                setTextSize(fontSizeSp)
                isLineNumberEnabled = showLineNumbers
                isEditable = false
                setContentPadding(topPx, 0)
                isHighlightCurrentLine = false
                isHighlightCurrentBlock = false
                isHighlightBracketPair = false
                isCursorAnimationEnabled = false
                // No word wrap: code is read by structure, and wrapped lines make
                // a diff impossible to scan. The gutter is pinned so it stays
                // anchored while the code scrolls horizontally underneath it —
                // without pinning it drifts with the scroll offset.
                isWordwrap = false
                // The line numbers must NOT be pinned. With wrapping off the code
                // scrolls horizontally, and 0.21.1's pinned panel does not inset
                // the text viewport — it only paints over it, so scrolled code
                // bleeds out to the left of the numbers. Unpinned, the numbers
                // travel with the content and can never overlap it. The cost is
                // that they scroll off-screen on long lines; `setLineNumberMarginLeft`
                // does not reserve the inset, and there is no separable panel API
                // in this version to fix it properly.
                setPinLineNumber(false)
                setScrollBarEnabled(true)
                tabWidth = 4
                setText(code)
                scrollToLine(this, code, jumpToLine)
            }
        },
        update = { editor ->
            editor.setContentPadding(topPx, 0)
            if (editor.editorLanguage !== soraLanguage) editor.setEditorLanguage(soraLanguage)
            if (editor.isLineNumberEnabled != showLineNumbers) editor.isLineNumberEnabled = showLineNumbers
            if (editor.text.toString() != code) editor.setText(code)
            scrollToLine(editor, code, jumpToLine)
        },
        onRelease = { it.release() },
    )
}

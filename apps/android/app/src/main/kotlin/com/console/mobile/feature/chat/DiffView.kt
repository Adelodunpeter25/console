package com.console.mobile.feature.chat

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.console.mobile.SharedNative.Diff
import com.console.mobile.SharedNative.DiffKind
import com.console.mobile.SharedNative.DiffLine
import com.console.mobile.core.util.getFileName
import com.console.mobile.ui.code.highlightCodeLine
import com.console.mobile.ui.code.languageForPath
import com.console.mobile.ui.components.FileIcon
import com.console.mobile.ui.theme.ConsoleColors
import com.console.mobile.ui.theme.ConsoleMonoFamily
import com.console.mobile.ui.theme.NewTheme
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.ChevronDown
import io.github.lyxnx.compose.ui.tablericons.outline.ChevronUp

/** Lines a diff shows before "Show more": the chat sheet and the Changes screen share it. */
const val DIFF_PREVIEW_LINES = 120

/** Visible row wash matching ConsoleColors for added/removed diff lines */
private val AddedLineBg = ConsoleColors.Syntax.DiffAddedBg
private val RemovedLineBg = ConsoleColors.Syntax.DiffRemovedBg

/**
 * Port of desktop's `DiffView` (`apps/desktop/.../chat/diff_view.rs`).
 * 3-column layout: line number gutter, +/- symbol, and syntax-colored text.
 */
@Composable
fun DiffView(
    diff: Diff,
    filePath: String? = null,
    maxCollapsedLines: Int = 60,
    showFileHeader: Boolean = true,
) {
    var expanded by remember(filePath, diff.lines.size) { mutableStateOf(false) }
    val language = remember(filePath) { languageForPath(filePath) }
    Column(
        modifier = Modifier.fillMaxWidth(),
    ) {
        if (showFileHeader && !filePath.isNullOrBlank()) {
            Row(
                modifier =
                    Modifier
                        .fillMaxWidth()
                        .padding(horizontal = 12.dp, vertical = 8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                FileIcon(filename = filePath, sizeDp = 13, modifier = Modifier.padding(end = 6.dp))
                Text(
                    text = getFileName(filePath),
                    color = NewTheme.TextSecondary,
                    fontSize = 11.sp,
                    fontFamily = ConsoleMonoFamily,
                    fontWeight = FontWeight.Medium,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f),
                )
                DiffSummaryBadge(addedCount = diff.added, removedCount = diff.removed)
            }
        }
        val visible = if (!expanded && diff.lines.size > maxCollapsedLines) diff.lines.take(maxCollapsedLines) else diff.lines
        Column(
            modifier = Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
        ) {
            visible.forEach { line ->
                DiffLineRow(line, language)
            }
        }
        if (!expanded && diff.lines.size > maxCollapsedLines) {
            Row(
                modifier =
                    Modifier
                        .fillMaxWidth()
                        .clickable {
                            expanded = true
                        }.padding(vertical = 8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Box(modifier = Modifier.weight(1f), contentAlignment = Alignment.Center) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Icon(TablerIcons.Outline.ChevronDown, contentDescription = null, tint = NewTheme.TextSecondary)
                        Text(
                            "Show ${diff.lines.size - maxCollapsedLines} more lines",
                            color = NewTheme.TextSecondary,
                            fontSize = 12.sp,
                            modifier = Modifier.padding(start = 4.dp),
                        )
                    }
                }
            }
        } else if (expanded && diff.lines.size > maxCollapsedLines) {
            Row(
                modifier =
                    Modifier
                        .fillMaxWidth()
                        .clickable {
                            expanded = false
                        }.padding(vertical = 8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Box(modifier = Modifier.weight(1f), contentAlignment = Alignment.Center) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Icon(TablerIcons.Outline.ChevronUp, contentDescription = null, tint = NewTheme.TextSecondary)
                        Text("Show less", color = NewTheme.TextSecondary, fontSize = 12.sp, modifier = Modifier.padding(start = 4.dp))
                    }
                }
            }
        }
    }
}

@Composable
private fun DiffLineRow(
    line: DiffLine,
    language: String,
) {
    val (gutter, fg, bg) =
        when (line.kind) {
            DiffKind.Added -> Triple("+", NewTheme.Success, AddedLineBg)
            DiffKind.Removed -> Triple("-", NewTheme.Danger, RemovedLineBg)
            DiffKind.Context -> Triple(" ", NewTheme.TextSecondary, Color.Transparent)
        }
    val lineNo =
        when (line.kind) {
            DiffKind.Added -> line.newNo?.toString() ?: ""
            DiffKind.Removed -> line.oldNo?.toString() ?: ""
            DiffKind.Context -> line.newNo?.toString() ?: ""
        }
    val highlighted =
        remember(line.text, language) {
            highlightCodeLine(line.text, language)
        }

    Row(
        modifier =
            Modifier
                .fillMaxWidth()
                .background(bg)
                .padding(horizontal = 8.dp, vertical = 1.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        // Column 1: Line number gutter (matching desktop 32dp width)
        Text(
            text = lineNo,
            color = NewTheme.TextGhost,
            fontSize = 10.sp,
            fontFamily = ConsoleMonoFamily,
            textAlign = TextAlign.End,
            modifier = Modifier.width(32.dp),
        )
        Text(
            text = gutter,
            color = fg,
            fontSize = 11.sp,
            fontFamily = ConsoleMonoFamily,
            fontWeight = FontWeight.Bold,
            textAlign = TextAlign.Center,
            modifier = Modifier.width(16.dp),
        )
        Text(
            text = highlighted,
            color = ConsoleColors.Syntax.Plain,
            fontSize = 12.sp,
            fontFamily = ConsoleMonoFamily,
            lineHeight = 17.sp,
            softWrap = false,
        )
    }
}

/**
 * "+12 -3" for a file or a group of files.
 *
 * [showZeroes] keeps a "0" on a side that counted nothing. A pure rename has
 * no line counts in git numstat, so without it the row showed a file with no
 * numbers at all, which reads as "not loaded yet" rather than "unchanged".
 * Chat surfaces leave it off, where a zero is noise.
 */
@Composable
fun DiffSummaryBadge(
    addedCount: Int,
    removedCount: Int,
    showZeroes: Boolean = false,
) {
    val showAdded = addedCount > 0 || showZeroes
    val showRemoved = removedCount > 0 || showZeroes
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        if (showAdded) {
            Text(
                "+$addedCount",
                color = com.console.mobile.ui.theme.NewTheme.Success,
                fontSize = 11.sp,
                fontFamily = ConsoleMonoFamily,
                fontWeight = FontWeight.SemiBold,
                maxLines = 1,
                softWrap = false,
            )
        }
        if (showRemoved) {
            Text(
                "-$removedCount",
                color = com.console.mobile.ui.theme.NewTheme.Danger,
                fontSize = 11.sp,
                fontFamily = ConsoleMonoFamily,
                fontWeight = FontWeight.SemiBold,
                maxLines = 1,
                softWrap = false,
            )
        }
    }
}

package com.console.mobile.feature.files

import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.material3.Icon
import androidx.compose.material3.LoadingIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.DpOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.console.mobile.SharedNative.GitBadgeInfo
import com.console.mobile.core.util.gitBadges
import com.console.mobile.core.util.gitRoleColor
import com.console.mobile.data.api.ConsoleApi
import com.console.mobile.data.model.isHtmlFileName
import com.console.mobile.ui.components.FileIcon
import com.console.mobile.ui.components.common.new.OverflowMenu
import com.console.mobile.ui.components.common.new.OverflowMenuItem
import com.console.mobile.ui.theme.NewTheme
import console.v1.FsTreeEntry
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.ChevronRight
import io.github.lyxnx.compose.ui.tablericons.outline.ChevronUp
import io.github.lyxnx.compose.ui.tablericons.outline.Code
import io.github.lyxnx.compose.ui.tablericons.outline.Download
import io.github.lyxnx.compose.ui.tablericons.outline.Folder
import io.github.lyxnx.compose.ui.tablericons.outline.FolderOpen
import io.github.lyxnx.compose.ui.tablericons.outline.Trash
import io.github.lyxnx.compose.ui.tablericons.outline.World
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/**
 * The git badge of every changed path under [root], and of every folder above
 * one — the rules come from the shared crate, so the phone and the desktop
 * badge the same file the same way. Empty when the folder is not a repository
 * or the server cannot be reached: the tree then shows no badges rather than
 * wrong ones.
 */
internal suspend fun loadGitBadges(
    api: ConsoleApi?,
    root: String?,
): Map<String, GitBadgeInfo> =
    withContext(Dispatchers.IO) {
        val repo = root ?: return@withContext emptyMap()
        try {
            val status = (api ?: return@withContext emptyMap()).getGitStatus(repo) ?: return@withContext emptyMap()
            val files = status.files
            gitBadges(files.map { it.path }, files.map { it.status })
        } catch (_: Exception) {
            emptyMap()
        }
    }

internal enum class TreeKind { Entry, Loading, Empty }

internal data class FlatRow(
    val key: String,
    val kind: TreeKind,
    val entry: FsTreeEntry? = null,
    val depth: Int,
)

internal fun flattenTree(
    roots: List<FsTreeEntry>,
    expanded: Set<String>,
    children: Map<String, List<FsTreeEntry>>,
    loading: Set<String>,
): List<FlatRow> {
    val out = mutableListOf<FlatRow>()

    fun visit(
        list: List<FsTreeEntry>,
        depth: Int,
    ) {
        val sorted = list.sortedWith(compareBy({ !it.is_dir }, { it.name.lowercase() }))
        for (e in sorted) {
            out.add(FlatRow("row:${e.path}", TreeKind.Entry, e, depth))
            if (e.is_dir && expanded.contains(e.path)) {
                val kids = children[e.path].orEmpty()
                when {
                    // Only a fetch that is still running shows a spinner. An
                    // expanded folder with no children and no fetch in flight
                    // is one whose load failed, and a spinner there would spin
                    // forever.
                    children[e.path] == null -> {
                        if (loading.contains(e.path)) {
                            out.add(FlatRow("loading:${e.path}", TreeKind.Loading, null, depth + 1))
                        }
                    }

                    kids.isEmpty() -> {
                        out.add(FlatRow("empty:${e.path}", TreeKind.Empty, null, depth + 1))
                    }

                    else -> {
                        visit(kids, depth + 1)
                    }
                }
            }
        }
    }
    visit(roots, 0)
    return out
}

/**,
 * Callbacks the tree rows need beyond plain navigation.
 */
internal data class FileTreeRowActions(
    val onDownload: (FsTreeEntry) -> Unit,
    val onDelete: (FsTreeEntry) -> Unit,
    val onOpenHtmlBrowser: (FsTreeEntry) -> Unit = {},
    val onOpenHtmlEditor: (FsTreeEntry) -> Unit = {},
)

/** One flattened tree row, including the placeholder rows for loading and empty folders. */
@Composable
internal fun FlatTreeRow(
    row: FlatRow,
    selected: Boolean,
    expanded: Boolean,
    badge: GitBadgeInfo?,
    actions: FileTreeRowActions,
    onPressDir: () -> Unit,
    onPressFile: () -> Unit,
) {
    when (row.kind) {
        TreeKind.Loading -> {
            Row(
                modifier = Modifier.fillMaxWidth().padding(start = (16 + row.depth * 18).dp).padding(vertical = 8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                LoadingIndicator(color = NewTheme.TextMuted, modifier = Modifier.size(14.dp))
                Text("Loading…", color = NewTheme.TextMuted, fontSize = 13.sp, modifier = Modifier.padding(start = 8.dp))
            }
        }

        TreeKind.Empty -> {
            Text(
                "(empty)",
                color = NewTheme.TextMuted,
                fontSize = 13.sp,
                fontStyle = FontStyle.Italic,
                modifier =
                    Modifier.padding(
                        start =
                            (
                                16 +
                                    row.depth * 18
                            ).dp,
                        top = 2.dp,
                        bottom = 8.dp,
                    ),
            )
        }

        TreeKind.Entry -> {
            val entry = row.entry ?: return
            TreeRowEntry(
                entry = entry,
                depth = row.depth,
                selected = selected,
                expanded = expanded,
                badge = badge,
                actions = actions,
                onPressDir = onPressDir,
                onPressFile = onPressFile,
            )
        }
    }
}

@Composable
internal fun TreeRowEntry(
    entry: FsTreeEntry,
    depth: Int,
    selected: Boolean,
    expanded: Boolean,
    badge: GitBadgeInfo?,
    actions: FileTreeRowActions,
    onPressDir: () -> Unit,
    onPressFile: () -> Unit,
    subtitle: String? = null,
) {
    var menuOpen by remember { mutableStateOf(false) }
    var menuOffset by remember { mutableStateOf(DpOffset.Zero) }
    val density = LocalDensity.current
    Box(modifier = Modifier.fillMaxWidth()) {
        Row(
            modifier =
                Modifier
                    .fillMaxWidth()
                    .background(if (selected) MaterialTheme.colorScheme.surfaceVariant else Color.Transparent)
                    .pointerInput(entry.path) {
                        detectTapGestures(
                            onTap = {
                                if (entry.is_dir) onPressDir() else onPressFile()
                            },
                            onLongPress = { offset ->
                                menuOffset = with(density) { DpOffset(offset.x.toDp(), offset.y.toDp()) }
                                menuOpen = true
                            },
                        )
                    }.padding(start = (16 + depth * 18).dp, end = 16.dp, top = 12.dp, bottom = 12.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            if (entry.is_dir) {
                Icon(
                    if (expanded) TablerIcons.Outline.ChevronUp else TablerIcons.Outline.ChevronRight,
                    contentDescription = null,
                    tint = NewTheme.TextMuted,
                    modifier = Modifier.size(14.dp),
                )
            } else {
                Box(modifier = Modifier.size(14.dp))
            }
            Box(modifier = Modifier.padding(start = 8.dp)) {
                if (entry.is_dir) {
                    Icon(
                        if (expanded) TablerIcons.Outline.FolderOpen else TablerIcons.Outline.Folder,
                        contentDescription = null,
                        // A folder carries the strongest badge beneath it, so the
                        // tint says what changed inside it.
                        tint = badge?.let { gitRoleColor(it.role) } ?: NewTheme.TextPrimary,
                        modifier = Modifier.size(20.dp),
                    )
                } else {
                    FileIcon(filename = entry.name, iconKey = entry.icon_key, sizeDp = 20)
                }
            }
            Text(
                entry.name,
                // The name carries the badge too, so a change is visible on the
                // label and not only on the icon.
                color = if (selected) NewTheme.TextPrimary else badge?.let { gitRoleColor(it.role) } ?: NewTheme.TextPrimary,
                fontSize = 16.sp,
                fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Normal,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.padding(start = 12.dp).weight(if (subtitle.isNullOrEmpty()) 1f else 0.45f, fill = subtitle.isNullOrEmpty()),
            )
            if (!subtitle.isNullOrEmpty()) {
                Text(
                    subtitle,
                    color = NewTheme.TextGhost,
                    fontSize = 12.sp,
                    maxLines = 1,
                    overflow = TextOverflow.StartEllipsis,
                    modifier = Modifier.padding(start = 8.dp).weight(0.55f),
                )
            }
            // The letter sits after the name, so a long name truncates instead of
            // pushing the badge off the row.
            if (badge != null) {
                Text(
                    badge.label,
                    color = gitRoleColor(badge.role),
                    fontSize = 12.sp,
                    fontWeight = FontWeight.Bold,
                    modifier = Modifier.width(14.dp),
                )
            }
        }
        if (menuOpen) {
            FileActionSheet(
                entry = entry,
                actions = actions,
                offset = menuOffset,
                onDismiss = { menuOpen = false },
            )
        }
    }
}

/** HTML files get open/download/delete; other files download/delete; folders only delete. */
@Composable
private fun FileActionSheet(
    entry: FsTreeEntry,
    actions: FileTreeRowActions,
    offset: DpOffset,
    onDismiss: () -> Unit,
) {
    OverflowMenu(expanded = true, offset = offset, onDismissRequest = onDismiss) {
        if (!entry.is_dir) {
            if (isHtmlFileName(entry.name)) {
                OverflowMenuItem(
                    label = "Open in editor",
                    icon = TablerIcons.Outline.Code,
                    onClick = {
                        onDismiss()
                        actions.onOpenHtmlEditor(entry)
                    },
                )
                OverflowMenuItem(
                    label = "Open in browser",
                    icon = TablerIcons.Outline.World,
                    onClick = {
                        onDismiss()
                        actions.onOpenHtmlBrowser(entry)
                    },
                )
            }
            OverflowMenuItem(
                label = "Download",
                icon = TablerIcons.Outline.Download,
                onClick = {
                    onDismiss()
                    actions.onDownload(entry)
                },
            )
        }
        OverflowMenuItem(
            label = "Delete",
            icon = TablerIcons.Outline.Trash,
            destructive = true,
            onClick = {
                onDismiss()
                actions.onDelete(entry)
            },
        )
    }
}

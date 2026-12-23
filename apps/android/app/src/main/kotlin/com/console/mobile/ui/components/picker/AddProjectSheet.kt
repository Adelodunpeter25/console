package com.console.mobile.ui.components.picker

import androidx.compose.runtime.Composable
import com.console.mobile.ui.components.common.new.BaseSheet
import com.console.mobile.ui.components.common.new.OptionRow
import com.console.mobile.ui.components.common.new.SectionCard
import com.console.mobile.ui.components.common.new.SectionDivider
import com.console.mobile.ui.theme.NewTheme
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.FolderOpen
import io.github.lyxnx.compose.ui.tablericons.outline.FolderPlus
import androidx.compose.material3.Icon
import androidx.compose.ui.Modifier
import androidx.compose.foundation.layout.size
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.unit.dp

/** The two ways to add a project: create one, or register a folder that already exists. */
@Composable
fun AddProjectSheet(
    onDismiss: () -> Unit,
    onNewProject: () -> Unit,
    onOpenFolder: () -> Unit,
) {
    BaseSheet(onDismiss = onDismiss, title = "Add project") {
        SectionCard {
            OptionRow(
                title = "New project",
                subtitle = "Start from scratch or clone a repo",
                leading = { SheetIcon(TablerIcons.Outline.FolderPlus) },
                onClick = onNewProject,
            )
            SectionDivider(startInset = 56.dp)
            OptionRow(
                title = "Open existing folder",
                subtitle = "Add a folder already on the server",
                leading = { SheetIcon(TablerIcons.Outline.FolderOpen) },
                onClick = onOpenFolder,
            )
        }
    }
}

@Composable
private fun SheetIcon(icon: ImageVector) {
    Icon(icon, contentDescription = null, tint = NewTheme.TextPrimary, modifier = Modifier.size(24.dp))
}

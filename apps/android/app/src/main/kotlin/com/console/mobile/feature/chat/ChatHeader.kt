package com.console.mobile.feature.chat

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.unit.dp
import com.console.mobile.ui.components.common.new.HeaderIconButton
import com.console.mobile.ui.components.common.new.OverflowMenu
import com.console.mobile.ui.components.common.new.OverflowMenuItem
import com.console.mobile.ui.components.common.new.PageHeader
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.BrandGit
import io.github.lyxnx.compose.ui.tablericons.outline.Clipboard
import io.github.lyxnx.compose.ui.tablericons.outline.DeviceMobile
import io.github.lyxnx.compose.ui.tablericons.outline.DotsVertical
import io.github.lyxnx.compose.ui.tablericons.outline.Folder
import io.github.lyxnx.compose.ui.tablericons.outline.Rocket
import io.github.lyxnx.compose.ui.tablericons.outline.Terminal2

/** Chat title bar with the shortcuts into the project's other tabs. */
@Composable
internal fun ChatHeader(
    sessionId: String,
    title: String,
    subtitle: String?,
    onBack: () -> Unit,
    onOpenFiles: () -> Unit,
    onOpenChanges: () -> Unit,
    onOpenPorts: () -> Unit,
    onOpenScripts: () -> Unit,
    scriptsAvailable: Boolean,
    onOpenDevices: () -> Unit,
    onOpenComputer: () -> Unit,
    onOpenTerminal: () -> Unit,
    modifier: Modifier = Modifier,
) {
    var overflowMenu by remember { mutableStateOf(false) }
    val clipboard = LocalClipboardManager.current
    PageHeader(
        title = title,
        subtitle = subtitle,
        blurred = true,
        modifier = modifier,
        onBack = onBack,
        actions = {
            HeaderIconButton(TablerIcons.Outline.Folder, "Open file", onClick = onOpenFiles)
            Box(modifier = Modifier.padding(start = 4.dp)) {
                HeaderIconButton(TablerIcons.Outline.DotsVertical, "More options", onClick = { overflowMenu = true })
                OverflowMenu(expanded = overflowMenu, onDismissRequest = { overflowMenu = false }) {
                    OverflowMenuItem(
                        label = "Copy session ID",
                        icon = TablerIcons.Outline.Clipboard,
                        onClick = {
                            overflowMenu = false
                            clipboard.setText(AnnotatedString(sessionId))
                        },
                    )
                    OverflowMenuItem(
                        label = "Open diff",
                        icon = TablerIcons.Outline.BrandGit,
                        onClick = {
                            overflowMenu = false
                            onOpenChanges()
                        },
                    )
                    if (scriptsAvailable) {
                        OverflowMenuItem(
                            label = "Run scripts",
                            icon = TablerIcons.Outline.Rocket,
                            onClick = {
                                overflowMenu = false
                                onOpenScripts()
                            },
                        )
                    }
                    OverflowMenuItem(
                        label = "Open devices",
                        icon = TablerIcons.Outline.DeviceMobile,
                        onClick = {
                            overflowMenu = false
                            onOpenDevices()
                        },
                    )
                    OverflowMenuItem(
                        label = "Open terminal",
                        icon = TablerIcons.Outline.Terminal2,
                        onClick = {
                            overflowMenu = false
                            onOpenTerminal()
                        },
                    )
                }
            }
        },
    )
}

package com.console.mobile.ui.components.common.new

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.FloatingToolbarDefaults
import androidx.compose.material3.HorizontalFloatingToolbar
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.unit.dp
import com.console.mobile.ui.theme.NewTheme
import dev.chrisbanes.haze.HazeState
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.Edit
import io.github.lyxnx.compose.ui.tablericons.outline.GitPullRequest
import io.github.lyxnx.compose.ui.tablericons.outline.Message
import io.github.lyxnx.compose.ui.tablericons.outline.Settings
import io.github.lyxnx.compose.ui.tablericons.outline.TrendingUp

enum class FloatingNavTab { Chats, Pilot, PullRequests, Usage, Settings }

/*
 * Floating pill navigation bar paired with a New Chat FAB (option #3).
 * Shown on top-level destinations (Home, Usage, Settings) and hidden inside
 * active workspaces (Chat, Files, Terminal) so they keep full vertical space.
 * The bar, its selected tab and the new-chat button are all full pills/circles.
 */

/** The bar's height; [FloatingBarClearance] in Header.kt is derived from it. */
internal val NavBarHeight = 64.dp

/** The New Chat button is larger than the bar so it reads as the primary action. */
private val NewChatButtonSize = 72.dp
private val BarShape = CircleShape
private val TabShape = CircleShape

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
fun FloatingNavBar(
    activeTab: FloatingNavTab,
    onSelectTab: (FloatingNavTab) -> Unit,
    onNewChat: () -> Unit,
    showPilot: Boolean = false,
    modifier: Modifier = Modifier,
    @Suppress("UNUSED_PARAMETER") hazeState: HazeState? = null,
) {
    Box(
        modifier = modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 12.dp),
        contentAlignment = Alignment.Center,
    ) {
        HorizontalFloatingToolbar(
            expanded = true,
            colors =
                FloatingToolbarDefaults.standardFloatingToolbarColors(
                    toolbarContainerColor = NewTheme.Card,
                    toolbarContentColor = NewTheme.TextPrimary,
                ),
            floatingActionButton = {
                FloatingToolbarDefaults.StandardFloatingActionButton(
                    onClick = onNewChat,
                    modifier = Modifier.size(NewChatButtonSize),
                    shape = CircleShape,
                    containerColor = NewTheme.Card,
                    contentColor = NewTheme.TextPrimary,
                ) {
                    Icon(
                        if (activeTab == FloatingNavTab.Pilot) PilotIconVector else TablerIcons.Outline.Edit,
                        contentDescription = if (activeTab == FloatingNavTab.Pilot) "New pilot" else "New chat",
                        modifier = Modifier.size(22.dp),
                    )
                }
            },
            modifier = Modifier.height(NavBarHeight),
        ) {
            NavPillItem(TablerIcons.Outline.Message, "Chats", activeTab == FloatingNavTab.Chats) { onSelectTab(FloatingNavTab.Chats) }
            if (showPilot) {
                NavPillItem(PilotIconVector, "Pilot", activeTab == FloatingNavTab.Pilot) { onSelectTab(FloatingNavTab.Pilot) }
            }
            NavPillItem(TablerIcons.Outline.GitPullRequest, "Pull Requests", activeTab == FloatingNavTab.PullRequests) {
                onSelectTab(FloatingNavTab.PullRequests)
            }
            NavPillItem(TablerIcons.Outline.TrendingUp, "Usage", activeTab == FloatingNavTab.Usage) { onSelectTab(FloatingNavTab.Usage) }
            NavPillItem(TablerIcons.Outline.Settings, "Settings", activeTab == FloatingNavTab.Settings) { onSelectTab(FloatingNavTab.Settings) }
        }
    }
}

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun NavPillItem(
    icon: ImageVector,
    contentDescription: String,
    selected: Boolean,
    onClick: () -> Unit,
) {
    val modifier = Modifier.width(60.dp)
    val interactionSource = remember { MutableInteractionSource() }
    val pressed by interactionSource.collectIsPressedAsState()
    val scale by animateFloatAsState(
        targetValue = if (pressed) 0.92f else 1f,
        animationSpec = MaterialTheme.motionScheme.fastSpatialSpec(),
        label = "navPillScale",
    )
    val bg by animateColorAsState(
        targetValue = if (selected) NewTheme.AccentWash else Color.Transparent,
        animationSpec = MaterialTheme.motionScheme.fastEffectsSpec(),
        label = "navPillBg",
    )
    val tint by animateColorAsState(
        targetValue = if (selected) NewTheme.Accent else NewTheme.TextSecondary,
        animationSpec = MaterialTheme.motionScheme.fastEffectsSpec(),
        label = "navPillTint",
    )
    Box(
        modifier =
            modifier
                .height(NavBarHeight - 8.dp)
                .graphicsLayer {
                    scaleX = scale
                    scaleY = scale
                }.clip(TabShape)
                .background(bg)
                .clickable(
                    interactionSource = interactionSource,
                    indication = null,
                    onClickLabel = contentDescription,
                    onClick = onClick,
                ),
        contentAlignment = Alignment.Center,
    ) {
        Icon(
            imageVector = icon,
            contentDescription = contentDescription,
            tint = tint,
            modifier = Modifier.size(20.dp),
        )
    }
}

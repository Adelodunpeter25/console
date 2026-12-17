package com.console.mobile.ui.components.common.new

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.composeunstyled.DragIndication
import com.composeunstyled.Scrim
import com.composeunstyled.Sheet
import com.composeunstyled.SheetDetent
import com.composeunstyled.UnstyledModalBottomSheet
import com.composeunstyled.rememberModalBottomSheetState
import com.console.mobile.ui.theme.ConsoleMonoFamily
import com.console.mobile.ui.theme.NewTheme
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.Check

private val Peek =
    SheetDetent("peek") { containerHeight, sheetHeight ->
        minOf(sheetHeight, containerHeight * 0.5f)
    }

/**
 * The shared bottom sheet of the new look: a full-height modal on the page
 * background, with an optional [title] and a padded content column.
 *
 * [scrollable] wraps the content in a vertical scroll, which suits a handful of
 * rows. Turn it off when the content owns its own scrolling (a `LazyColumn`):
 * nesting two vertical scrollers crashes, so such content should size itself
 * with `Modifier.weight(1f, fill = false)` instead.
 */
@Composable
fun BaseSheet(
    onDismiss: () -> Unit,
    title: String? = null,
    scrollable: Boolean = true,
    skipPartiallyExpanded: Boolean = false,
    containerColor: Color = NewTheme.SurfaceContainerLow,
    content: @Composable ColumnScope.() -> Unit,
) {
    val sheetState =
        rememberModalBottomSheetState(
            initialDetent = if (skipPartiallyExpanded) SheetDetent.FullyExpanded else Peek,
            detents =
                if (skipPartiallyExpanded) {
                    listOf(SheetDetent.Hidden, SheetDetent.FullyExpanded)
                } else {
                    listOf(SheetDetent.Hidden, Peek, SheetDetent.FullyExpanded)
                },
        )

    LaunchedEffect(sheetState.isIdle, sheetState.currentDetent) {
        if (sheetState.isIdle && sheetState.currentDetent == SheetDetent.Hidden) {
            onDismiss()
        }
    }

    UnstyledModalBottomSheet(
        state = sheetState,
        overlay = { Scrim(scrimColor = Color.Black.copy(alpha = 0.45f)) },
    ) {
        Sheet(
            modifier =
                Modifier
                    .statusBarsPadding()
                    .padding(top = 12.dp)
                    .clip(RoundedCornerShape(topStart = 32.dp, topEnd = 32.dp))
                    .background(containerColor)
                    .fillMaxWidth()
                    .navigationBarsPadding()
                    .imePadding(),
        ) {
            Column(
                modifier =
                    Modifier
                        .fillMaxWidth()
                        .then(if (scrollable) Modifier.verticalScroll(rememberScrollState()) else Modifier)
                        .padding(horizontal = 16.dp)
                        .padding(bottom = 24.dp),
            ) {
                Box(
                    modifier = Modifier.fillMaxWidth().padding(top = 12.dp, bottom = 10.dp),
                    contentAlignment = Alignment.Center,
                ) {
                    DragIndication(
                        modifier =
                            Modifier
                                .background(NewTheme.TextMuted.copy(alpha = 0.4f), RoundedCornerShape(100))
                                .width(32.dp)
                                .height(4.dp),
                    )
                }
                if (title != null) SheetTitle(title)
                content()
            }
        }
    }
}

/** Title of a [BaseSheet]. Public so a sheet that supplies its own layout can still match. */
@Composable
fun SheetTitle(title: String) {
    Text(
        title,
        color = NewTheme.TextPrimary,
        style = MaterialTheme.typography.titleLarge,
        modifier = Modifier.padding(start = 4.dp, bottom = 10.dp),
    )
}

/**
 * A selectable row for a [Section] inside a sheet: title, optional subtitle, an
 * optional [leading] glyph (a status dot), an optional [trailing] control (a
 * star, say), and a check on the selection.
 */
@Composable
fun OptionRow(
    title: String,
    modifier: Modifier = Modifier,
    subtitle: String? = null,
    selected: Boolean = false,
    monoSubtitle: Boolean = false,
    leading: (@Composable () -> Unit)? = null,
    titleBadge: (@Composable () -> Unit)? = null,
    trailing: (@Composable () -> Unit)? = null,
    onClick: () -> Unit,
) {
    Row(
        modifier = modifier.fillMaxWidth().clickable(onClick = onClick).padding(horizontal = 18.dp, vertical = 14.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (leading != null) {
            leading()
            Spacer(modifier = Modifier.size(14.dp))
        }
        Column(modifier = Modifier.weight(1f)) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Text(
                    title,
                    color = NewTheme.TextPrimary,
                    fontSize = 17.sp,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f, fill = false),
                )
                if (titleBadge != null) titleBadge()
            }
            if (!subtitle.isNullOrBlank()) {
                Text(
                    subtitle,
                    color = NewTheme.TextMuted,
                    fontSize = if (monoSubtitle) 12.sp else 13.sp,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    fontFamily = if (monoSubtitle) ConsoleMonoFamily else null,
                    modifier = Modifier.padding(top = 1.dp),
                )
            }
        }
        if (trailing != null) {
            trailing()
            Spacer(modifier = Modifier.size(12.dp))
        }
        if (selected) {
            Icon(
                TablerIcons.Outline.Check,
                contentDescription = "Selected",
                tint = NewTheme.Accent,
                modifier = Modifier.size(20.dp),
            )
        }
    }
}

/**
 * A pill in a horizontal tab row (the provider tabs). The selected one takes the
 * accent; [leading] is an optional glyph before the label.
 */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
fun TabPill(
    label: String,
    selected: Boolean,
    modifier: Modifier = Modifier,
    leading: (@Composable () -> Unit)? = null,
    onClick: () -> Unit,
) {
    val shape = RoundedCornerShape(NewTheme.ChipRadius)
    val interactionSource = remember { MutableInteractionSource() }
    val pressed by interactionSource.collectIsPressedAsState()
    val scale by animateFloatAsState(
        targetValue = if (pressed) 0.95f else 1f,
        animationSpec = MaterialTheme.motionScheme.fastSpatialSpec(),
        label = "tabPillScale",
    )
    val bg by animateColorAsState(
        targetValue = if (selected) NewTheme.Accent.copy(alpha = 0.18f) else NewTheme.Card,
        animationSpec = MaterialTheme.motionScheme.fastEffectsSpec(),
        label = "tabPillBg",
    )
    val borderColor by animateColorAsState(
        targetValue = if (selected) NewTheme.Accent.copy(alpha = 0.35f) else NewTheme.CardBorder,
        animationSpec = MaterialTheme.motionScheme.fastEffectsSpec(),
        label = "tabPillBorder",
    )
    Row(
        modifier =
            modifier
                .graphicsLayer {
                    scaleX = scale
                    scaleY = scale
                }.clip(shape)
                .background(bg)
                .border(1.dp, borderColor, shape)
                .clickable(interactionSource = interactionSource, indication = null, onClick = onClick)
                .padding(horizontal = 14.dp, vertical = 9.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (leading != null) {
            leading()
            Spacer(Modifier.size(6.dp))
        }
        Text(
            label,
            color = if (selected) NewTheme.Accent else NewTheme.TextSecondary,
            fontSize = 14.sp,
            fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Medium,
            maxLines = 1,
        )
    }
}

/** A square tab with just an icon (the favourites tab). */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
fun IconTabPill(
    icon: androidx.compose.ui.graphics.vector.ImageVector,
    contentDescription: String,
    selected: Boolean,
    modifier: Modifier = Modifier,
    onClick: () -> Unit,
) {
    val shape = RoundedCornerShape(NewTheme.ChipRadius)
    val interactionSource = remember { MutableInteractionSource() }
    val pressed by interactionSource.collectIsPressedAsState()
    val scale by animateFloatAsState(
        targetValue = if (pressed) 0.93f else 1f,
        animationSpec = MaterialTheme.motionScheme.fastSpatialSpec(),
        label = "iconTabPillScale",
    )
    val bg by animateColorAsState(
        targetValue = if (selected) NewTheme.Accent.copy(alpha = 0.18f) else NewTheme.Card,
        animationSpec = MaterialTheme.motionScheme.fastEffectsSpec(),
        label = "iconTabPillBg",
    )
    val borderColor by animateColorAsState(
        targetValue = if (selected) NewTheme.Accent.copy(alpha = 0.35f) else NewTheme.CardBorder,
        animationSpec = MaterialTheme.motionScheme.fastEffectsSpec(),
        label = "iconTabPillBorder",
    )
    Box(
        modifier =
            modifier
                .size(38.dp)
                .graphicsLayer {
                    scaleX = scale
                    scaleY = scale
                }.clip(shape)
                .background(bg)
                .border(1.dp, borderColor, shape)
                .clickable(interactionSource = interactionSource, indication = null, onClick = onClick),
        contentAlignment = Alignment.Center,
    ) {
        Icon(
            icon,
            contentDescription = contentDescription,
            tint = if (selected) NewTheme.Accent else NewTheme.TextSecondary,
            modifier = Modifier.size(18.dp),
        )
    }
}

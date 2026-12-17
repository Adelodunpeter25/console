package com.console.mobile.ui.components.common.new

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.material3.ButtonGroupDefaults
import androidx.compose.ui.Alignment
import androidx.compose.ui.draw.clip
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.Icon
import androidx.compose.material3.FilledTonalIconButton
import androidx.compose.material3.IconButtonDefaults
import androidx.compose.material3.LoadingIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import com.console.mobile.ui.theme.NewTheme
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.Plus

enum class ActionButtonKind { Primary, Secondary, Danger }

/**
 * Filled, rounded button. [ActionButtonKind.Secondary] is a raised card-coloured
 * surface (no outline), [ActionButtonKind.Danger] is red text on the same
 * surface, [ActionButtonKind.Primary] is the white call to action.
 *
 * [compact] is the small inline size for buttons that sit inside a row.
 */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
fun ActionButton(
    text: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    kind: ActionButtonKind = ActionButtonKind.Secondary,
    enabled: Boolean = true,
    loading: Boolean = false,
    icon: ImageVector? = null,
    compact: Boolean = false,
    /** Fill for non-primary kinds. Defaults to the theme's grouped-card surface. */
    surface: Color = MaterialTheme.colorScheme.surfaceContainer,
) {
    val scheme = MaterialTheme.colorScheme
    val fill =
        when (kind) {
            ActionButtonKind.Primary -> scheme.primary
            ActionButtonKind.Secondary, ActionButtonKind.Danger -> surface
        }
    val content =
        when {
            kind == ActionButtonKind.Primary -> scheme.onPrimary
            !enabled -> scheme.onSurfaceVariant
            kind == ActionButtonKind.Danger -> scheme.error
            else -> scheme.onSurface
        }
    // M3 Button supplies ripple, press state, semantics and content colour; the
    // old hand-rolled Row had none of those.
    Button(
        onClick = onClick,
        modifier = modifier,
        enabled = enabled && !loading,
        shape = RoundedCornerShape(if (compact) NewTheme.ChipRadius else NewTheme.FieldRadius),
        colors =
            ButtonDefaults.buttonColors(
                containerColor = fill,
                contentColor = content,
                disabledContainerColor = if (kind == ActionButtonKind.Primary) scheme.primary.copy(alpha = 0.12f) else fill,
                disabledContentColor = scheme.onSurfaceVariant,
            ),
        contentPadding = PaddingValues(horizontal = if (compact) 14.dp else 20.dp, vertical = if (compact) 9.dp else 15.dp),
    ) {
        when {
            loading -> LoadingIndicator(modifier = Modifier.size(if (compact) 16.dp else 20.dp))
            icon != null -> Icon(icon, contentDescription = null, modifier = Modifier.size(if (compact) 14.dp else 18.dp))
        }
        if (loading || icon != null) Spacer(Modifier.size(8.dp))
        Text(
            text,
            style = if (compact) MaterialTheme.typography.labelLarge else MaterialTheme.typography.bodyLarge,
            fontWeight = FontWeight.SemiBold,
            maxLines = 1,
        )
    }
}

/** Set by [PageHeader] around its actions so their buttons join into one connected pill. */
val LocalHeaderGroup = androidx.compose.runtime.compositionLocalOf { false }

/** Related icon buttons joined into one pill: round outer ends, small inner corners. */
@Composable
fun TonalButtonGroup(
    modifier: Modifier = Modifier,
    content: @Composable RowScope.() -> Unit,
) {
    androidx.compose.runtime.CompositionLocalProvider(
        LocalHeaderGroup provides true,
        androidx.compose.material3.LocalMinimumInteractiveComponentSize provides androidx.compose.ui.unit.Dp.Unspecified,
    ) {
        Row(
            modifier = modifier.clip(CircleShape).background(NewTheme.SurfaceContainerHighest),
            horizontalArrangement = Arrangement.spacedBy(ButtonGroupDefaults.ConnectedSpaceBetween),
            verticalAlignment = Alignment.CenterVertically,
            content = content,
        )
    }
}

/** Tonal icon button with custom content; joins the header pill when inside one. */
@Composable
fun TonalIconButton(
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    content: @Composable () -> Unit,
) {
    val grouped = LocalHeaderGroup.current
    FilledTonalIconButton(
        onClick = onClick,
        enabled = enabled,
        shape = if (grouped) RoundedCornerShape(4.dp) else CircleShape,
        colors =
            IconButtonDefaults.filledTonalIconButtonColors(
                containerColor = if (grouped) Color.Transparent else NewTheme.SurfaceContainerHighest,
                disabledContainerColor = if (grouped) Color.Transparent else NewTheme.SurfaceContainerHighest,
            ),
        modifier = modifier.then(if (grouped) Modifier.size(width = 48.dp, height = 42.dp) else Modifier.size(40.dp)),
        content = content,
    )
}

/** A tonal icon button for screen headers and toolbars. */
@Composable
fun HeaderIconButton(
    icon: ImageVector,
    contentDescription: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    tint: Color = NewTheme.TextPrimary,
    enabled: Boolean = true,
) {
    TonalIconButton(onClick = onClick, enabled = enabled, modifier = modifier) {
        Icon(
            icon,
            contentDescription = contentDescription,
            tint = if (enabled) tint else NewTheme.TextMuted,
            modifier = Modifier.size(22.dp),
        )
    }
}

/** Round "+" for a screen header, to add an item (environment, server, folder). */
@Composable
fun AddButton(
    contentDescription: String,
    onClick: () -> Unit,
) {
    HeaderIconButton(TablerIcons.Outline.Plus, contentDescription, onClick)
}

package com.console.mobile.ui.components.picker

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.console.mobile.core.icons.getProviderIconKey
import com.console.mobile.ui.components.ProviderIcon
import com.console.mobile.ui.theme.NewTheme
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.Check

/**
 * Compact chip that opens a picker — shows the provider logo instead of the
 * generic glyph when the current value names a known provider.
 */
@Composable
fun PickerChip(
    icon: ImageVector,
    label: String,
    modifier: Modifier = Modifier,
    provider: String? = null,
    enabled: Boolean = true,
    /** Fill. [NewTheme.Card] on the page; pass [NewTheme.Raised] when the chip sits on a card (the composer bubble). */
    surface: Color = NewTheme.Card,
    onClick: () -> Unit,
) {
    Row(
        modifier =
            modifier
                .alpha(if (enabled) 1f else 0.45f)
                .clip(RoundedCornerShape(NewTheme.ChipRadius))
                .background(surface)
                .clickable(enabled = enabled, onClick = onClick)
                .padding(horizontal = 11.dp, vertical = 7.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (provider != null && getProviderIconKey(provider) != null) {
            ProviderIcon(provider = provider, sizeDp = 14)
        } else {
            Icon(icon, contentDescription = null, tint = NewTheme.TextSecondary, modifier = Modifier.size(14.dp))
        }
        Text(
            label,
            color = NewTheme.TextSecondary,
            fontSize = 12.sp,
            fontWeight = FontWeight.Medium,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.padding(start = 5.dp),
        )
    }
}

/** Tap-to-toggle Plan chip: lit while Plan mode is on. */
@Composable
fun PlanChip(
    on: Boolean,
    onClick: () -> Unit,
) {
    val tint = if (on) NewTheme.Primary else NewTheme.TextSecondary
    Row(
        modifier =
            Modifier
                .clip(RoundedCornerShape(NewTheme.ChipRadius))
                .background(if (on) NewTheme.Primary.copy(alpha = 0.16f) else NewTheme.Card)
                .clickable(onClickLabel = if (on) "Turn Plan mode off" else "Turn Plan mode on", onClick = onClick)
                .padding(horizontal = 11.dp, vertical = 7.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(
            modifier =
                Modifier
                    .size(15.dp)
                    .clip(RoundedCornerShape(4.dp))
                    .background(if (on) NewTheme.Primary else Color.Transparent)
                    .border(1.5.dp, tint, RoundedCornerShape(4.dp)),
            contentAlignment = Alignment.Center,
        ) {
            if (on) Icon(TablerIcons.Outline.Check, contentDescription = null, tint = NewTheme.OnPrimary, modifier = Modifier.size(11.dp))
        }
        Text(
            "Plan",
            color = tint,
            fontSize = 12.sp,
            fontWeight = FontWeight.Medium,
            modifier = Modifier.padding(start = 5.dp),
        )
    }
}

package com.console.mobile.ui.components.common.new

import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.console.mobile.ui.theme.NewTheme
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.ArrowLeft
import io.github.lyxnx.compose.ui.tablericons.outline.X

/**
 * A page header that swaps to a search field when [open]. [header] is the
 * normal header and should carry a button that sets [open]; back and the
 * arrow both call [onClose].
 */
@Composable
fun ExpandingSearchHeader(
    open: Boolean,
    query: String,
    onQueryChange: (String) -> Unit,
    onClose: () -> Unit,
    placeholder: String,
    modifier: Modifier = Modifier,
    backgroundColor: Color = NewTheme.Background,
    blurred: Boolean = true,
    header: @Composable () -> Unit,
) {
    BackHandler(enabled = open, onBack = onClose)
    AnimatedContent(
        targetState = open,
        transitionSpec = { fadeIn() togetherWith fadeOut() },
        modifier = modifier,
        label = "expandingSearchHeader",
    ) { searching ->
        if (searching) {
            SearchHeader(query, onQueryChange, onClose, placeholder, backgroundColor, blurred)
        } else {
            header()
        }
    }
}

@Composable
private fun SearchHeader(
    query: String,
    onQueryChange: (String) -> Unit,
    onClose: () -> Unit,
    placeholder: String,
    backgroundColor: Color,
    blurred: Boolean,
) {
    val focusRequester = remember { FocusRequester() }
    LaunchedEffect(Unit) {
        try {
            focusRequester.requestFocus()
        } catch (_: Exception) {
        }
    }
    Box(modifier = Modifier.fillMaxWidth().height(PageHeaderHeight)) {
        if (blurred) {
            BlurredHeaderScrim(backgroundColor = backgroundColor, blurRadius = HeaderBlurRadius)
        } else {
            Box(modifier = Modifier.matchParentSize().background(backgroundColor))
        }
        Row(
            modifier =
                Modifier
                    .fillMaxWidth()
                    .padding(top = PageHeaderHeight - PageHeaderRowHeight)
                    .height(PageHeaderRowHeight)
                    .padding(horizontal = 16.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            CompositionLocalProvider(LocalHeaderButtonMode provides HeaderButtonMode.Round) {
                HeaderIconButton(
                    icon = TablerIcons.Outline.ArrowLeft,
                    contentDescription = "Close search",
                    onClick = onClose,
                    modifier = Modifier.padding(end = 8.dp),
                )
            }
            Row(
                modifier =
                    Modifier
                        .weight(1f)
                        .height(42.dp)
                        .clip(CircleShape)
                        .background(NewTheme.SurfaceContainerHighest)
                        .padding(horizontal = 18.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                BasicTextField(
                    value = query,
                    onValueChange = onQueryChange,
                    singleLine = true,
                    textStyle = TextStyle(color = NewTheme.TextPrimary, fontSize = 16.sp),
                    cursorBrush = SolidColor(NewTheme.Accent),
                    modifier = Modifier.weight(1f).focusRequester(focusRequester),
                    decorationBox = { innerTextField ->
                        Box(contentAlignment = Alignment.CenterStart) {
                            if (query.isEmpty()) {
                                Text(placeholder, color = NewTheme.TextMuted, fontSize = 16.sp, maxLines = 1)
                            }
                            innerTextField()
                        }
                    },
                )
                if (query.isNotEmpty()) {
                    Box(
                        modifier = Modifier.size(28.dp).clip(CircleShape).clickable(onClickLabel = "Clear") { onQueryChange("") },
                        contentAlignment = Alignment.Center,
                    ) {
                        Icon(TablerIcons.Outline.X, contentDescription = "Clear", tint = NewTheme.TextSecondary, modifier = Modifier.size(16.dp))
                    }
                }
            }
        }
    }
}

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
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.SearchBarDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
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

@OptIn(ExperimentalMaterial3Api::class)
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
            HeaderIconButton(
                icon = TablerIcons.Outline.ArrowLeft,
                contentDescription = "Close search",
                onClick = onClose,
                modifier = Modifier.padding(end = 8.dp),
            )
            SearchBarDefaults.InputField(
                query = query,
                onQueryChange = onQueryChange,
                onSearch = {},
                expanded = false,
                onExpandedChange = {},
                placeholder = { Text(placeholder, maxLines = 1) },
                trailingIcon =
                    if (query.isNotEmpty()) {
                        {
                            Icon(
                                TablerIcons.Outline.X,
                                contentDescription = "Clear",
                                modifier = Modifier.size(18.dp).clip(CircleShape).clickable(onClickLabel = "Clear") { onQueryChange("") },
                            )
                        }
                    } else {
                        null
                    },
                colors =
                    SearchBarDefaults.inputFieldColors(
                        focusedContainerColor = NewTheme.SurfaceContainerHighest,
                        unfocusedContainerColor = NewTheme.SurfaceContainerHighest,
                    ),
                modifier = Modifier.weight(1f).height(42.dp).focusRequester(focusRequester),
            )
        }
    }
}

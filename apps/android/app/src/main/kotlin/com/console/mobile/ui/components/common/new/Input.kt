package com.console.mobile.ui.components.common.new

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextField
import androidx.compose.material3.TextFieldDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.console.mobile.ui.theme.ConsoleMonoFamily
import com.console.mobile.ui.theme.NewTheme
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.Eye
import io.github.lyxnx.compose.ui.tablericons.outline.EyeOff

/** A form field: accent heading over a [Section] card holding borderless text input. */
@Composable
fun TextInput(
    label: String,
    value: String,
    onValueChange: (String) -> Unit,
    placeholder: String,
    singleLine: Boolean = true,
    monospace: Boolean = false,
    keyboardType: KeyboardType = KeyboardType.Text,
    /** Mask the text and ask the keyboard not to learn or suggest it (tokens, passwords). */
    secret: Boolean = false,
    focusRequester: FocusRequester? = null,
) {
    // Masked fields get an eye to reveal what was pasted; hidden by default.
    var revealed by remember { mutableStateOf(false) }
    Section(label) {
        TextField(
            value = value,
            onValueChange = onValueChange,
            placeholder = { Text(placeholder, color = NewTheme.TextGhost, fontSize = 15.sp) },
            singleLine = singleLine,
            visualTransformation = if (secret && !revealed) PasswordVisualTransformation() else VisualTransformation.None,
            trailingIcon =
                if (secret) {
                    {
                        IconButton(onClick = { revealed = !revealed }) {
                            Icon(
                                imageVector = if (revealed) TablerIcons.Outline.EyeOff else TablerIcons.Outline.Eye,
                                contentDescription = if (revealed) "Hide" else "Show",
                                tint = NewTheme.TextMuted,
                                modifier = Modifier.size(20.dp),
                            )
                        }
                    }
                } else {
                    null
                },
            keyboardOptions =
                KeyboardOptions(
                    keyboardType = if (secret) KeyboardType.Password else keyboardType,
                    autoCorrectEnabled = if (secret) false else null,
                ),
            textStyle =
                TextStyle(
                    color = NewTheme.TextPrimary,
                    fontSize = 16.sp,
                    fontFamily = if (monospace) ConsoleMonoFamily else null,
                ),
            colors =
                TextFieldDefaults.colors(
                    focusedContainerColor = Color.Transparent,
                    unfocusedContainerColor = Color.Transparent,
                    disabledContainerColor = Color.Transparent,
                    focusedIndicatorColor = Color.Transparent,
                    unfocusedIndicatorColor = Color.Transparent,
                    disabledIndicatorColor = Color.Transparent,
                    cursorColor = NewTheme.Accent,
                ),
            modifier = Modifier.fillMaxWidth().then(if (focusRequester != null) Modifier.focusRequester(focusRequester) else Modifier),
        )
    }
}

/**
 * A labelled field that lives inside an existing card.
 *
 * [TextInput] is the standalone version — an accent heading over its own
 * card. This is the row form, for a sheet that puts several fields in one
 * card: the label sits inside the card, above the field, the way a form
 * reads.
 */
@Composable
fun TextFieldRow(
    label: String,
    value: String,
    onValueChange: (String) -> Unit,
    placeholder: String,
    singleLine: Boolean = true,
    monospace: Boolean = false,
    keyboardType: KeyboardType = KeyboardType.Text,
    /** True for the last field in a card: it stands off the card's bottom edge. */
    last: Boolean = false,
) {
    Text(
        label.uppercase(),
        color = NewTheme.TextSecondary,
        fontSize = 12.sp,
        fontWeight = FontWeight.Medium,
        modifier = Modifier.padding(start = 18.dp, end = 18.dp, top = 16.dp, bottom = 6.dp),
    )
    // The field is its own rounded box inside the card, so the label above
    // it reads as a caption rather than as a heading for the whole card.
    Box(
        modifier =
            Modifier
                .fillMaxWidth()
                .padding(horizontal = 14.dp)
                .padding(bottom = if (last) 14.dp else 0.dp)
                .clip(RoundedCornerShape(NewTheme.FieldRadius))
                .border(1.dp, NewTheme.Divider, RoundedCornerShape(NewTheme.FieldRadius))
                .background(NewTheme.Field),
    ) {
        TextField(
            value = value,
            onValueChange = onValueChange,
            placeholder = { Text(placeholder, color = NewTheme.TextGhost, fontSize = 15.sp) },
            singleLine = singleLine,
            keyboardOptions = KeyboardOptions(keyboardType = keyboardType),
            textStyle =
                TextStyle(
                    color = NewTheme.TextPrimary,
                    fontSize = 16.sp,
                    fontFamily = if (monospace) ConsoleMonoFamily else null,
                ),
            colors =
                TextFieldDefaults.colors(
                    focusedContainerColor = Color.Transparent,
                    unfocusedContainerColor = Color.Transparent,
                    disabledContainerColor = Color.Transparent,
                    focusedIndicatorColor = Color.Transparent,
                    unfocusedIndicatorColor = Color.Transparent,
                    disabledIndicatorColor = Color.Transparent,
                    cursorColor = NewTheme.Accent,
                ),
            modifier = Modifier.fillMaxWidth(),
        )
    }
}

/**
 * A choice between a few options, as pills in a [Section] card. The selected
 * option takes the accent.
 */
@Composable
fun <T> ChoiceGroup(
    label: String,
    options: List<Pair<T, String>>,
    selected: T,
    onSelect: (T) -> Unit,
) {
    Section(label) {
        Row(modifier = Modifier.fillMaxWidth().padding(10.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            options.forEach { (value, text) ->
                val on = value == selected
                Box(
                    modifier =
                        Modifier
                            .weight(1f)
                            .clip(RoundedCornerShape(NewTheme.ChipRadius))
                            .background(if (on) NewTheme.Accent.copy(alpha = 0.18f) else Color.White.copy(alpha = 0.05f))
                            .clickable { onSelect(value) }
                            .padding(vertical = 12.dp),
                    contentAlignment = Alignment.Center,
                ) {
                    Text(
                        text,
                        color = if (on) NewTheme.Accent else NewTheme.TextSecondary,
                        fontSize = 14.sp,
                        fontWeight = if (on) FontWeight.SemiBold else FontWeight.Normal,
                        maxLines = 1,
                    )
                }
            }
        }
    }
}

/**
 * A text field with no heading, for panels that already say what it is for (an
 * answer box under a question). Filled with [NewTheme.Raised] so it reads on a
 * [NewTheme.Card] surface.
 */
@Composable
fun InlineTextInput(
    value: String,
    onValueChange: (String) -> Unit,
    placeholder: String,
    modifier: Modifier = Modifier,
    maxLines: Int = 4,
    keyboardType: KeyboardType = KeyboardType.Text,
) {
    TextField(
        value = value,
        onValueChange = onValueChange,
        placeholder = { Text(placeholder, color = NewTheme.TextGhost, fontSize = 15.sp) },
        maxLines = maxLines,
        keyboardOptions = KeyboardOptions(keyboardType = keyboardType),
        textStyle = TextStyle(color = NewTheme.TextPrimary, fontSize = 16.sp),
        shape = RoundedCornerShape(NewTheme.InputRadius),
        colors =
            TextFieldDefaults.colors(
                focusedContainerColor = NewTheme.Raised,
                unfocusedContainerColor = NewTheme.Raised,
                disabledContainerColor = NewTheme.Raised,
                focusedIndicatorColor = Color.Transparent,
                unfocusedIndicatorColor = Color.Transparent,
                disabledIndicatorColor = Color.Transparent,
                cursorColor = NewTheme.Accent,
            ),
        modifier = modifier.fillMaxWidth(),
    )
}

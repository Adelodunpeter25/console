package com.console.mobile.feature.settings

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.foundation.layout.Row
import com.console.mobile.AppContainer
import com.console.mobile.ui.components.common.new.Section
import com.console.mobile.ui.theme.NewTheme

/** Opt-out for crash reports. Takes effect on the next report, without a restart. */
@Composable
fun CrashReportingSection() {
    var enabled by remember { mutableStateOf(AppContainer.preferencesStore.crashReportingEnabled) }
    Section("Diagnostics") {
        Row(
            modifier = Modifier.fillMaxWidth().padding(horizontal = 18.dp, vertical = 14.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Column(modifier = Modifier.weight(1f).padding(end = 12.dp)) {
                Text("Send crash reports", color = NewTheme.TextPrimary, fontSize = 17.sp)
                Text(
                    "Sends crash details to help fix bugs. No chats, files or keys.",
                    color = NewTheme.TextSecondary,
                    fontSize = 13.sp,
                )
            }
            Switch(
                checked = enabled,
                onCheckedChange = {
                    enabled = it
                    AppContainer.preferencesStore.crashReportingEnabled = it
                },
            )
        }
    }
}

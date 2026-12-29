package com.console.mobile.ui.components.common.new

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.Switch
import androidx.compose.material3.SwitchDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.Check

/**
 * Pending/queued state for switch rows, shared by the settings screens.
 *
 * One change runs at a time per group; a toggle tapped while one is running
 * is remembered and started as soon as it finishes, so its row can flip
 * optimisticly right away instead of ignoring the tap.
 */
class PendingToggle {
    /** Id of the toggle whose change is running; only its row shows pending. */
    var pendingId by mutableStateOf<String?>(null)
        private set

    /** A toggle tapped while another was running, waiting its turn. */
    private var queued: Pair<String, Boolean>? = null

    fun isPending(id: String): Boolean = pendingId == id

    /**
     * Decide whether [id] may start now. When another change is running, the
     * tap is queued and false comes back: the caller still flips its row so
     * the tap shows, and starts the change from [finish].
     */
    fun begin(
        id: String,
        enabled: Boolean,
    ): Boolean {
        if (pendingId != null) {
            queued = id to enabled
            return false
        }
        pendingId = id
        return true
    }

    /** Finish the running change and hand back the queued one, if any. */
    fun finish(): Pair<String, Boolean>? {
        pendingId = null
        val next = queued ?: return null
        queued = null
        pendingId = next.first
        return next
    }

    fun clear() {
        pendingId = null
        queued = null
    }
}

/** A switch that dims and spins only while its own change is running. */
@Composable
fun ToggleSwitch(
    checked: Boolean,
    pending: Boolean,
    onCheckedChange: (Boolean) -> Unit,
    modifier: Modifier = Modifier,
) {
    // The fixed width reserves the spinner space, so the row does not jump when it appears.
    Box(modifier = modifier.width(78.dp), contentAlignment = Alignment.CenterEnd) {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            if (pending) {
                CircularProgressIndicator(modifier = Modifier.size(18.dp), strokeWidth = 2.dp)
            }
            Switch(
                checked = checked,
                onCheckedChange = onCheckedChange,
                enabled = !pending,
                thumbContent =
                    if (checked) {
                        { Icon(TablerIcons.Outline.Check, contentDescription = null, modifier = Modifier.size(SwitchDefaults.IconSize)) }
                    } else {
                        null
                    },
            )
        }
    }
}

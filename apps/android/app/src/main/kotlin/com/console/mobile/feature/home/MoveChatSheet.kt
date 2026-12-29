package com.console.mobile.feature.home

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.console.mobile.AppContainer
import com.console.mobile.core.util.formatModelName
import com.console.mobile.data.model.ChatMove
import com.console.mobile.data.model.MoveModel
import com.console.mobile.data.model.MovedChat
import com.console.mobile.data.model.formatBytes
import com.console.mobile.data.repo.MoveSheetState
import com.console.mobile.data.repo.MoveStep
import com.console.mobile.ui.components.common.new.ActionButton
import com.console.mobile.ui.components.common.new.ActionButtonKind
import com.console.mobile.ui.components.common.new.Banner
import com.console.mobile.ui.components.common.new.BaseSheet
import com.console.mobile.ui.components.common.new.OptionRow
import com.console.mobile.ui.components.common.new.SectionCard
import com.console.mobile.ui.components.common.new.SectionDivider
import com.console.mobile.ui.theme.NewTheme

/** How the sheet and the chat describe a move under way. */
internal fun moveText(move: ChatMove): String =
    when (move.state) {
        "sending" -> {
            if (move.totalBytes > 0) {
                "Sending to ${move.serverName}: ${formatBytes(move.sentBytes.coerceAtMost(move.totalBytes))} of ${formatBytes(move.totalBytes)}"
            } else {
                "Sending to ${move.serverName}…"
            }
        }

        "unpacking" -> {
            "Setting up on ${move.serverName}…"
        }

        "finishing" -> {
            move.waiting.ifEmpty { "Finishing…" }
        }

        else -> {
            "Preparing to move to ${move.serverName}…"
        }
    }

@Composable
private fun Line(text: String) = Text(text, color = NewTheme.TextSecondary, fontSize = 14.sp, modifier = Modifier.fillMaxWidth().padding(start = 4.dp, end = 4.dp, bottom = 12.dp))

@Composable
private fun ColumnScope.WideButton(
    text: String,
    kind: ActionButtonKind = ActionButtonKind.Secondary,
    onClick: () -> Unit,
) = ActionButton(text = text, onClick = onClick, kind = kind, modifier = Modifier.fillMaxWidth().padding(top = 12.dp))

/** The "Move to another server" sheet, shown over whatever screen asked for it. */
@Composable
fun MoveChatSheet() {
    val state by AppContainer.chatMoves.state.collectAsStateWithLifecycle()
    val sheet = state.sheet ?: return
    BaseSheet(onDismiss = AppContainer.chatMoves::closeSheet, title = "Move to another server") {
        MoveStepContent(sheet, state.running[sheet.chatId])
        sheet.error?.let { Banner(it, modifier = Modifier.padding(top = 12.dp)) }
    }
}

@Composable
private fun ColumnScope.MoveStepContent(
    sheet: MoveSheetState,
    move: ChatMove?,
) {
    val moves = AppContainer.chatMoves
    when (val step = sheet.step) {
        is MoveStep.Busy -> {
            Line(step.text)
            LinearProgressIndicator(color = NewTheme.Accent, modifier = Modifier.fillMaxWidth())
        }

        is MoveStep.Notice -> {
            Line(step.text)
        }

        is MoveStep.Pick -> {
            Servers(step)
        }

        is MoveStep.Model -> {
            Models(step)
        }

        is MoveStep.Large -> {
            Line("This sends ${String.format("%.1f", step.size / (1024.0 * 1024.0 * 1024.0))} GB to ${step.server.name}, which can take a while.")
            WideButton("Send it", ActionButtonKind.Primary) { moves.start(step.server, confirmLarge = true) }
        }

        is MoveStep.Running -> {
            Line(move?.let(::moveText) ?: "Starting…")
            if (move != null && move.state == "sending" && move.totalBytes > 0) {
                val done = (move.sentBytes.toFloat() / move.totalBytes).coerceIn(0f, 1f)
                LinearProgressIndicator(progress = { done }, color = NewTheme.Accent, modifier = Modifier.fillMaxWidth())
            } else {
                LinearProgressIndicator(color = NewTheme.Accent, modifier = Modifier.fillMaxWidth())
            }
            Text(
                "You can close this. The move goes on by itself.",
                color = NewTheme.TextMuted,
                fontSize = 13.sp,
                modifier = Modifier.padding(start = 4.dp, top = 12.dp),
            )
            if (sheet.undecided) {
                WideButton("Keep waiting", ActionButtonKind.Primary, onClick = moves::closeSheet)
                WideButton("Use it here") { moves.unlock(sheet.chatId) }
            }
            WideButton("Cancel move", onClick = moves::cancel)
        }

        is MoveStep.Done -> {
            Line("This chat is now on ${step.moved.serverName}.")
            if (step.moved.left.isNotEmpty()) Line("Did not go along: ${step.moved.left.joinToString(", ")}.")
            WideButton("Open", ActionButtonKind.Primary) { moves.open(step.moved) }
        }
    }
}

@Composable
private fun Servers(step: MoveStep.Pick) {
    Line(
        when {
            step.blocked.isNotEmpty() -> {
                step.blocked
            }

            step.servers.isEmpty() -> {
                "You have no other server to move it to."
            }

            else -> {
                "The conversation, code, unsaved work and .env files move there, and this copy is deleted. " +
                    "Terminals, browser tabs and MCP sign-ins stay behind."
            }
        },
    )
    if (step.servers.isEmpty()) return
    SectionCard {
        step.servers.forEachIndexed { index, server ->
            if (index > 0) SectionDivider()
            val whyNot =
                when {
                    step.blocked.isNotEmpty() -> null
                    !server.allows -> "Remote access is off there"
                    !server.online -> "Offline"
                    else -> null
                }
            val open = step.blocked.isEmpty() && whyNot == null
            OptionRow(server.name, modifier = Modifier.alpha(if (open) 1f else 0.5f), subtitle = whyNot) {
                if (open) AppContainer.chatMoves.pickServer(server)
            }
        }
    }
}

@Composable
private fun Models(step: MoveStep.Model) {
    if (step.providers.isEmpty()) {
        Line("${step.server.name} is not signed in to any model. Sign in to one there first.")
        return
    }
    Line("${step.server.name} does not have this chat's model. Pick one to go on with.")
    val rows = step.providers.flatMap { provider -> provider.models.map { provider to it } }
    SectionCard {
        rows.forEachIndexed { index, (provider, model) ->
            if (index > 0) SectionDivider()
            OptionRow(formatModelName(model.id), subtitle = provider.displayName) {
                AppContainer.chatMoves.start(step.server, MoveModel(model.id, model.provider.ifEmpty { provider.name }))
            }
        }
    }
}

/** What a chat shows in place of its composer while it moves, and once it has. */
@Composable
internal fun ChatMoveBar(
    chatId: String,
    move: ChatMove?,
    moved: MovedChat?,
) {
    val moves = AppContainer.chatMoves
    Row(
        modifier =
            Modifier
                .fillMaxWidth()
                .padding(horizontal = 12.dp)
                .padding(bottom = 8.dp)
                .clip(RoundedCornerShape(NewTheme.CardRadius))
                .background(NewTheme.Card)
                .padding(horizontal = 18.dp, vertical = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        val text =
            when {
                move != null -> moveText(move)
                moved == null -> ""
                moved.pending -> "This chat is moving to ${moved.serverName}."
                else -> "This chat moved to ${moved.serverName}."
            }
        Text(text, color = NewTheme.TextSecondary, fontSize = 14.sp, modifier = Modifier.weight(1f))
        if (move != null) {
            ActionButton("Details", onClick = { moves.openSheet(chatId) }, compact = true)
        } else if (moved != null) {
            ActionButton("Use it here", onClick = { moves.unlock(chatId) }, compact = true)
            if (!moved.pending) {
                ActionButton("Open", onClick = { moves.open(moved) }, kind = ActionButtonKind.Primary, compact = true)
            }
        }
    }
}

package com.console.mobile.feature.chat

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.layout.LayoutCoordinates
import com.console.mobile.AppContainer
import com.console.mobile.core.util.ComposerTrigger
import com.console.mobile.core.util.SEARCH_DEBOUNCE_MS
import com.console.mobile.core.util.filterChatRefs
import com.console.mobile.data.store.ProviderState
import console.v1.FileSearchResult
import console.v1.SessionListItem
import console.v1.SlashCommandInfo
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** Autocomplete data for the composer: slash commands, chat refs, file search. */
class AutocompleteState(
    val slashCommands: List<SlashCommandInfo>,
    val chatRefSessions: List<SessionListItem>,
    val mentionResults: List<FileSearchResult>,
)

/**
 * Loads autocomplete results for the current trigger.
 */
@Composable
fun rememberAutocompleteState(
    sessionId: String,
    trigger: ComposerTrigger?,
    chatServer: String?,
    projectRoot: String?,
    projectIdArg: String?,
    sessionCwd: String?,
): AutocompleteState {
    var slashCommands by remember(sessionId, projectRoot) { mutableStateOf<List<SlashCommandInfo>>(emptyList()) }
    LaunchedEffect(sessionId, projectRoot, trigger is ComposerTrigger.Slash) {
        if (trigger is ComposerTrigger.Slash && slashCommands.isEmpty()) {
            slashCommands = AppContainer.assistRepository.listSlashCommands(sessionId, chatServer, projectRoot)
        }
    }
    var chatRefSessions by remember(sessionId) { mutableStateOf<List<SessionListItem>>(emptyList()) }
    LaunchedEffect(sessionId, trigger is ComposerTrigger.Chat) {
        if (trigger is ComposerTrigger.Chat) {
            chatRefSessions =
                AppContainer.assistRepository.listChatRefs(
                    sessionId,
                    projectId = projectIdArg,
                    cwd = sessionCwd,
                    newChatServerId = chatServer,
                )
        }
    }
    LaunchedEffect(chatServer, trigger is ComposerTrigger.Model) {
        if (trigger is ComposerTrigger.Model && chatServer != null) {
            val providers = AppContainer.providerStateHolder.stateOf(chatServer).providers
            providers.forEach { launch { AppContainer.providerRepository.loadModels(chatServer, it.name) } }
        }
    }
    var mentionResults by remember { mutableStateOf<List<FileSearchResult>>(emptyList()) }
    LaunchedEffect(trigger) {
        val t = trigger
        if (t is ComposerTrigger.Mention) {
            delay(SEARCH_DEBOUNCE_MS)
            mentionResults = AppContainer.assistRepository.searchMentionFiles(sessionId, t.query, projectRoot, chatServer)
        } else {
            mentionResults = emptyList()
        }
    }

    return AutocompleteState(slashCommands, chatRefSessions, mentionResults)
}

/**
 * The autocomplete popup for the current trigger, anchored to the field.
 */
@Composable
fun ComposerAutocompleteHost(
    trigger: ComposerTrigger?,
    fieldCoordinates: LayoutCoordinates?,
    data: AutocompleteState,
    mentions: MentionState,
    providerState: ProviderState,
    sessionId: String,
) {
    val anchor = fieldCoordinates
    if (anchor != null) {
        when (val t = trigger) {
            is ComposerTrigger.Slash -> {
                val items = data.slashCommands.filter { it.name.contains(t.query, ignoreCase = true) }
                if (items.isNotEmpty()) {
                    ComposerAutocompletePopup(anchor = anchor) {
                        items.take(20).forEach { cmd ->
                            SlashCommandSuggestionRow(command = cmd) {
                                applySkillSuggestion(mentions, cmd, t.start)
                            }
                        }
                    }
                }
            }

            is ComposerTrigger.Chat -> {
                val items = filterChatRefs(data.chatRefSessions, sessionId, t.query)
                if (items.isNotEmpty()) {
                    ComposerAutocompletePopup(anchor = anchor) {
                        items.take(20).forEach { session ->
                            ChatRefSuggestionRow(session = session) {
                                applyChatSuggestion(mentions, session, t.start)
                            }
                        }
                    }
                }
            }

            is ComposerTrigger.Model -> {
                // Same catalog the model picker uses: live models per provider
                // when loaded, static catalog entries otherwise.
                val items = mutableListOf<Pair<String, String>>()
                for (prov in providerState.providers.filter { it.connected != false }) {
                    val models = providerState.modelsByProvider[prov.name] ?: prov.models
                    for (m in models) {
                        if (t.query.isEmpty() ||
                            m.id.contains(t.query, ignoreCase = true) ||
                            prov.name.contains(t.query, ignoreCase = true)
                        ) {
                            items += prov.name to m.id
                        }
                    }
                }
                if (items.isNotEmpty()) {
                    ComposerAutocompletePopup(anchor = anchor) {
                        items.take(20).forEach { (prov, modelId) ->
                            ModelReferenceSuggestionRow(provider = prov, modelId = modelId) {
                                applyModelSuggestion(mentions, prov, modelId, t.start)
                            }
                        }
                    }
                }
            }

            is ComposerTrigger.Mention -> {
                if (data.mentionResults.isNotEmpty()) {
                    ComposerAutocompletePopup(anchor = anchor) {
                        data.mentionResults.take(20).forEach { file ->
                            FileMentionSuggestionRow(file = file) {
                                applyFileSuggestion(mentions, file, t.start)
                            }
                        }
                    }
                }
            }

            null -> {}
        }
    }
}

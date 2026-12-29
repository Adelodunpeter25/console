package com.console.mobile.feature.chat

import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.console.mobile.AppContainer
import com.console.mobile.SharedNative
import com.console.mobile.core.chat.isNewChatId
import com.console.mobile.core.util.ComposerTrigger
import com.console.mobile.core.util.ModelMention
import com.console.mobile.core.util.detectComposerTrigger
import com.console.mobile.core.util.parseChatMentions
import com.console.mobile.core.util.parseFileMentions
import com.console.mobile.core.util.parseModelMentions
import com.console.mobile.core.util.parseSkillMentions
import com.console.mobile.core.util.sessionSlug
import console.v1.FileSearchResult
import console.v1.SessionListItem
import console.v1.SlashCommandInfo
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import java.util.UUID

/**
 * Text-field state for the composer: the [TextFieldValue] mirror, the
 * confirmed-mention sets (only popup-picked mentions collapse to chips and
 * delete atomically), and the field anchor for the autocomplete popup.
 * Upload chip states live in ChatStateHolder; [rememberMentionDerived]
 * folds them into the visual.
 */
class MentionState internal constructor(
    val sessionId: String,
    val onChange: (String) -> Unit,
) {
    var fieldValue by mutableStateOf(TextFieldValue(text = "", selection = TextRange(0)))

    // Paths inserted from the autocomplete popup. Only these count as
    // confirmed chips for atomic backspace - freshly typed query text
    // (even when it parses as a mention) keeps char-by-char deletion.
    var confirmedPaths by mutableStateOf(setOf<String>())
    var confirmedSkills by mutableStateOf(setOf<String>())
    var confirmedChatRefs by mutableStateOf(setOf<String>())
    var confirmedModelRefs by mutableStateOf(setOf<String>())
    var confirmedModelProviders by mutableStateOf<Map<String, String>>(emptyMap())
    var fieldCoordinates by mutableStateOf<LayoutCoordinates?>(null)

    /**
     * External text wins; keep the cursor where it was, clamped. The IME's
     * composing range belonged to the old text, so it is dropped: kept, the
     * keyboard can commit the old word back into a field a send just cleared.
     * Complete mentions in it (restored drafts, uploads) draw as chips, so they
     * are confirmed here and delete as chips too.
     */
    fun syncExternal(value: String) {
        if (fieldValue.text != value) {
            fieldValue = TextFieldValue(text = value, selection = TextRange(minOf(fieldValue.selection.start, value.length)))
            confirmedPaths =
                confirmedPaths +
                parseFileMentions(value)
                    .filter { value.getOrNull(it.range.last + 1)?.isWhitespace() == true }
                    .map { it.path }
        }
    }

    fun confirmPath(path: String) {
        confirmedPaths = confirmedPaths + path
    }
}

/** Derived mention styling + trigger, recomputed from the field text. */
internal class MentionDerived(
    val trigger: ComposerTrigger?,
    val mentionVisual: MentionVisual,
)

@Composable
internal fun rememberMentionDerived(
    state: MentionState,
    sessionId: String,
): MentionDerived {
    // Paths inserted from the autocomplete popup. Only these count as
    // confirmed chips for atomic backspace — freshly typed `@query` text
    // (even when it parses as a mention) keeps char-by-char deletion.
    // Upload states for pick-time file chips: in-flight mentions show a
    // spinner pill, failed ones a red chip you can delete.
    val uploadingMentions by remember(sessionId) {
        AppContainer.chatStateHolder.sessions
            .map { it[sessionId]?.uploadingMentions ?: emptySet() }
            .distinctUntilChanged()
    }.collectAsStateWithLifecycle(initialValue = emptySet())
    val failedMentions by remember(sessionId) {
        AppContainer.chatStateHolder.sessions
            .map { it[sessionId]?.failedMentions ?: emptySet() }
            .distinctUntilChanged()
    }.collectAsStateWithLifecycle(initialValue = emptySet())
    val uploadPercent by remember(sessionId) {
        AppContainer.chatStateHolder.sessions
            .map { it[sessionId]?.uploadPercent ?: emptyMap() }
            .distinctUntilChanged()
    }.collectAsStateWithLifecycle(initialValue = emptyMap())
    val trigger = remember(state.fieldValue) { detectComposerTrigger(state.fieldValue.text, state.fieldValue.selection.start) }
    // Accent-wash styling for @-mention ranges (desktop file_mention_chip parity).
    // The in-progress autocomplete query keeps its raw `@query` text — only
    // confirmed mentions (picked from the popup) collapse to filename pills.
    val confirmedMentions =
        remember(state.fieldValue.text, trigger) {
            val all = parseFileMentions(state.fieldValue.text)
            val t = trigger
            if (t is ComposerTrigger.Mention) {
                val cursor = state.fieldValue.selection.start
                all.filterNot { it.range.first < cursor && it.range.last + 1 > t.start }
            } else {
                all
            }
        }
    val confirmedSkillMentions =
        remember(state.fieldValue.text, trigger, state.confirmedSkills) {
            val all =
                com.console.mobile.core.util
                    .parseSkillMentions(state.fieldValue.text)
                    .filter { it.name in state.confirmedSkills }
            val t = trigger
            if (t is ComposerTrigger.Slash) {
                val cursor = state.fieldValue.selection.start
                all.filterNot { it.range.first < cursor && it.range.last + 1 > t.start }
            } else {
                all
            }
        }
    val confirmedChatMentions =
        remember(state.fieldValue.text, trigger, state.confirmedChatRefs) {
            val all =
                com.console.mobile.core.util
                    .parseChatMentions(state.fieldValue.text)
                    .filter { it.slug in state.confirmedChatRefs }
            val t = trigger
            if (t is ComposerTrigger.Chat) {
                val cursor = state.fieldValue.selection.start
                all.filterNot { it.range.first < cursor && it.range.last + 1 > t.start }
            } else {
                all
            }
        }
    val mentionVisual =
        remember(state.fieldValue.text, confirmedMentions, confirmedSkillMentions, confirmedChatMentions, state.confirmedModelProviders, uploadingMentions, failedMentions, uploadPercent) {
            val modelMentions =
                com.console.mobile.core.util
                    .parseModelMentions(state.fieldValue.text)
                    .map { it.copy(provider = state.confirmedModelProviders[it.modelId]) }
            buildMentionVisual(
                state.fieldValue.text,
                confirmedMentions,
                confirmedSkillMentions,
                confirmedChatMentions,
                modelMentions,
                uploadingMentions,
                failedMentions,
                uploadPercent,
            )
        }
    return MentionDerived(trigger, mentionVisual)
}

internal fun applySuggestion(
    state: MentionState,
    insert: String,
    replaceFrom: Int,
) {
    val current = state.fieldValue.text
    val cursor =
        state.fieldValue.selection.start
            .coerceIn(0, current.length)
    val newText = current.substring(0, replaceFrom) + insert + current.substring(cursor)
    state.fieldValue = TextFieldValue(text = newText, selection = TextRange(replaceFrom + insert.length))
    state.onChange(newText)
}

internal fun applyChatSuggestion(
    state: MentionState,
    session: SessionListItem,
    replaceFrom: Int,
) {
    val slug = sessionSlug(session).ifBlank { session.id }
    state.confirmedChatRefs = state.confirmedChatRefs + slug
    applySuggestion(state, "\$$slug ", replaceFrom)
}

internal fun applyFileSuggestion(
    state: MentionState,
    file: FileSearchResult,
    replaceFrom: Int,
) {
    val path = if (file.is_dir && !file.relative_path.endsWith('/')) "${file.relative_path}/" else file.relative_path
    state.confirmedPaths = state.confirmedPaths + path
    applySuggestion(state, "@$path ", replaceFrom)
}

internal fun applyModelSuggestion(
    state: MentionState,
    provider: String,
    modelId: String,
    replaceFrom: Int,
) {
    state.confirmedModelRefs = state.confirmedModelRefs + modelId
    state.confirmedModelProviders = state.confirmedModelProviders + (modelId to provider)
    applySuggestion(state, "#" + modelId + " ", replaceFrom)
}

internal fun applySkillSuggestion(
    state: MentionState,
    command: SlashCommandInfo,
    replaceFrom: Int,
) {
    state.confirmedSkills = state.confirmedSkills + command.name
    applySuggestion(state, "/${command.name} ", replaceFrom)
}

internal fun insertedText(
    old: TextFieldValue,
    new: TextFieldValue,
): Pair<Int, String>? {
    val added = new.text.length - old.text.length
    if (added <= 0) return null
    val at = new.selection.start - added
    if (at < 0) return null
    val inserted = new.text.substring(at, at + added)
    return if (old.text.substring(0, at) + inserted + old.text.substring(at) == new.text) at to inserted else null
}

/**
 * Handles one field edit: large-paste collapse to an upload chip,
 * chip-atomic backspace for confirmed mentions, confirmation pruning,
 * and pending-upload pruning. Extracted verbatim from the composer body.
 */
internal fun handleFieldChange(
    state: MentionState,
    new: TextFieldValue,
) {
    val pasted = insertedText(state.fieldValue, new)
    if (pasted != null && !isNewChatId(state.sessionId) && SharedNative.isLargePaste(pasted.second)) {
        val (at, text) = pasted
        val placeholder = "pasted_" + UUID.randomUUID().toString().take(8)
        val token = "@$placeholder "
        val collapsed = state.fieldValue.text.substring(0, at) + token + state.fieldValue.text.substring(at)
        state.fieldValue = TextFieldValue(text = collapsed, selection = TextRange(at + token.length))
        state.confirmPath(placeholder)
        state.onChange(collapsed)
        AppContainer.chatRepository.uploadLargePaste(state.sessionId, placeholder, text) { path ->
            state.confirmedPaths = state.confirmedPaths + path
        }
        return
    }
    // Chip-atomic backspace: a single delete ending inside a
    // confirmed mention removes the whole `@path` instead of
    // one character (which would drop back to plain text).
    // Freshly typed queries are never confirmed, so typing
    // keeps char-by-char deletion.
    val old = state.fieldValue
    var nextText = new.text
    var nextSelection: TextRange? = null
    if (old.selection.collapsed &&
        new.selection.collapsed &&
        new.text.length == old.text.length - 1 &&
        new.selection.start + 1 == old.selection.start
    ) {
        val deletedAt = new.selection.start
        if (deletedAt >= 0 &&
            deletedAt < old.text.length &&
            old.text.removeRange(deletedAt, deletedAt + 1) == new.text
        ) {
            val mentions = parseFileMentions(old.text)
            val skills =
                com.console.mobile.core.util
                    .parseSkillMentions(old.text)
            val chats =
                com.console.mobile.core.util
                    .parseChatMentions(old.text)
            val models =
                com.console.mobile.core.util
                    .parseModelMentions(old.text)
            var targetStart: Int? = null
            var targetEnd: Int? = null
            var targetModel: ModelMention? = null

            val modelTarget =
                models.firstOrNull { deletedAt in it.range && it.modelId in state.confirmedModelRefs }
                    ?: if (old.text[deletedAt].isWhitespace()) {
                        models.firstOrNull {
                            it.range.last + 1 == deletedAt &&
                                it.modelId in state.confirmedModelRefs
                        }
                    } else {
                        null
                    }
            if (modelTarget != null) {
                targetStart = modelTarget.range.first
                targetEnd =
                    if (old.text[deletedAt].isWhitespace() &&
                        modelTarget.range.last + 1 == deletedAt
                    ) {
                        deletedAt + 1
                    } else {
                        modelTarget.range.last + 1
                    }
                targetModel = modelTarget
            }

            val fileTarget =
                mentions.firstOrNull { deletedAt in it.range && it.path in state.confirmedPaths }
                    ?: if (old.text[deletedAt].isWhitespace()) {
                        mentions.firstOrNull {
                            it.range.last + 1 == deletedAt &&
                                it.path in state.confirmedPaths
                        }
                    } else {
                        null
                    }
            if (fileTarget != null) {
                targetStart = fileTarget.range.first
                targetEnd =
                    if (old.text[deletedAt].isWhitespace() &&
                        fileTarget.range.last + 1 == deletedAt
                    ) {
                        deletedAt + 1
                    } else {
                        fileTarget.range.last + 1
                    }
            } else {
                val skillTarget =
                    skills.firstOrNull { deletedAt in it.range && it.name in state.confirmedSkills }
                        ?: if (old.text[deletedAt].isWhitespace()) {
                            skills.firstOrNull {
                                it.range.last + 1 == deletedAt &&
                                    it.name in state.confirmedSkills
                            }
                        } else {
                            null
                        }
                if (skillTarget != null) {
                    targetStart = skillTarget.range.first
                    targetEnd =
                        if (old.text[deletedAt].isWhitespace() &&
                            skillTarget.range.last + 1 == deletedAt
                        ) {
                            deletedAt + 1
                        } else {
                            skillTarget.range.last + 1
                        }
                } else {
                    val chatTarget =
                        chats.firstOrNull { deletedAt in it.range && it.slug in state.confirmedChatRefs }
                            ?: if (old.text[deletedAt].isWhitespace()) {
                                chats.firstOrNull {
                                    it.range.last + 1 == deletedAt &&
                                        it.slug in state.confirmedChatRefs
                                }
                            } else {
                                null
                            }
                    if (chatTarget != null) {
                        targetStart = chatTarget.range.first
                        targetEnd =
                            if (old.text[deletedAt].isWhitespace() &&
                                chatTarget.range.last + 1 == deletedAt
                            ) {
                                deletedAt + 1
                            } else {
                                chatTarget.range.last + 1
                            }
                    }
                }
            }

            if (targetModel != null) state.confirmedModelRefs = state.confirmedModelRefs - targetModel.modelId
            if (targetModel != null) state.confirmedModelProviders = state.confirmedModelProviders - targetModel.modelId
            if (targetStart != null && targetEnd != null) {
                // Don't leave a doubled or leading space where the chip was.
                val boundaryBefore = targetStart == 0 || old.text[targetStart - 1].isWhitespace()
                if (boundaryBefore && old.text.getOrNull(targetEnd) == ' ') targetEnd += 1
                nextText = old.text.removeRange(targetStart, targetEnd)
                nextSelection = TextRange(targetStart)
            }
        }
    }
    // Prune confirmations whose text is gone.
    state.confirmedPaths = state.confirmedPaths.filter { "@$it" in nextText }.toSet()
    state.confirmedSkills = state.confirmedSkills.filter { "/$it" in nextText }.toSet()
    state.confirmedChatRefs = state.confirmedChatRefs.filter { "\$$it" in nextText }.toSet()
    state.confirmedModelRefs = state.confirmedModelRefs.filter { "#" + it in nextText }.toSet()
    state.confirmedModelProviders = state.confirmedModelProviders.filterKeys { it in state.confirmedModelRefs }
    // Pending upload mentions track their placeholder text too: a
    // deleted chip must not block send or poison a later upload.
    AppContainer.chatStateHolder.update(state.sessionId) { current ->
        current.copy(
            uploadingMentions = current.uploadingMentions.filter { "@$it" in nextText }.toSet(),
            failedMentions = current.failedMentions.filter { "@$it" in nextText }.toSet(),
        )
    }
    state.fieldValue =
        if (nextSelection != null) {
            TextFieldValue(text = nextText, selection = nextSelection)
        } else {
            new
        }
    state.onChange(nextText)
}

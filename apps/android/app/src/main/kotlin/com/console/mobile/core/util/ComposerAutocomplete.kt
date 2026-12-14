package com.console.mobile.core.util

import com.console.mobile.SharedNative

/**
 * Debounce for file-search requests. Kept identical to the desktop's
 * quick-open and autocomplete so typing feels the same on both clients.
 */
const val SEARCH_DEBOUNCE_MS = 100L

sealed class ComposerTrigger {
    abstract val start: Int
    abstract val query: String

    data class Slash(
        override val start: Int,
        override val query: String,
    ) : ComposerTrigger()

    data class Mention(
        override val start: Int,
        override val query: String,
    ) : ComposerTrigger()

    data class Chat(
        override val start: Int,
        override val query: String,
    ) : ComposerTrigger()

    data class Model(
        override val start: Int,
        override val query: String,
    ) : ComposerTrigger()
}

/**
 * Detects an active `/`-command or `@`-mention trigger ending at [cursor].
 * `/` counts at the start of the message or after whitespace, matching the
 * desktop app; `@` counts anywhere as long as there's no whitespace between it
 * and the cursor.
 */
fun detectComposerTrigger(
    text: String,
    cursor: Int,
): ComposerTrigger? {
    val found = SharedNative.composerTrigger(text, cursor) ?: return null
    val range = found.start until found.end
    return when (found.kind) {
        SharedNative.ComposerTriggerKind.SLASH -> ComposerTrigger.Slash(range.first, found.query)
        SharedNative.ComposerTriggerKind.FILE -> ComposerTrigger.Mention(range.first, found.query)
        SharedNative.ComposerTriggerKind.CHAT -> ComposerTrigger.Chat(range.first, found.query)
        SharedNative.ComposerTriggerKind.MODEL -> ComposerTrigger.Model(range.first, found.query)
    }
}

/**
 * Chat-title slug, mirroring the server's SlugifyTitle: lowercase, every
 * run of non-letters/digits collapsed to one '-', trimmed. A `$` ref typed
 * from this slug resolves server-side against the chat's title.
 */
fun slugifyChatTitle(title: String): String = SharedNative.composerTriggerSlug(title)

/** Server slug when present; local slugify only for hand-built rows. */
fun sessionSlug(session: console.v1.SessionListItem): String =
    session.slug.takeIf { it.isNotBlank() } ?: slugifyChatTitle(session.title)

/**
 * `$` chat-ref suggestions from the same-project session list: the current
 * chat is excluded (the server refuses self-references too), and the query
 * matches the title slug, the title, or the session id prefix.
 */
fun filterChatRefs(
    sessions: List<console.v1.SessionListItem>,
    currentSessionId: String,
    query: String,
): List<console.v1.SessionListItem> {
    // `$` search accepts spaces: slugify so "agent control" matches its slug.
    val q = slugifyChatTitle(query)
    return sessions
        .filter { it.id != currentSessionId }
        .filter { s ->
            q.isEmpty() ||
                sessionSlug(s).contains(q) ||
                s.title.lowercase().contains(q) ||
                s.id.lowercase().startsWith(q)
        }.sortedWith(
            compareByDescending<console.v1.SessionListItem> { s ->
                val slug = sessionSlug(s)
                when {
                    q.isEmpty() -> 0
                    slug.startsWith(q) -> 3
                    s.id.lowercase().startsWith(q) -> 2
                    s.title.lowercase().startsWith(q) -> 1
                    else -> 0
                }
            }.thenBy { it.title },
        )
}

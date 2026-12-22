package com.console.mobile.core.util

import com.console.mobile.SharedNative
import com.console.mobile.data.model.ResolvedMention

/**
 * `@`-mention ranges in composer/bubble text. Desktop parity
 * (file_mention_chip.rs): a mention starts at `@` on a whitespace (or
 * text-start) boundary and runs to the next whitespace, so emails like
 * `a@b.com` never match.
 */
data class FileMention(
    val range: IntRange,
    val path: String,
) {
    val label: String get() = path.substringAfterLast('/')
}

private val trailingPunctuation = setOf(',', '.', ';', ':', '!', '?')

fun parseFileMentions(text: String): List<FileMention> {
    val out = mutableListOf<FileMention>()
    var i = 0
    while (i < text.length) {
        if (text[i] == '@' && (i == 0 || text[i - 1].isWhitespace())) {
            var j = i + 1
            while (j < text.length && !text[j].isWhitespace()) j++
            var end = j
            while (end > i + 1 && text[end - 1] in trailingPunctuation) end--
            if (end > i + 1) out += FileMention(i until end, text.substring(i + 1, end))
            i = j
        } else {
            i++
        }
    }
    return out
}

/*
 * `$` chat-ref ranges in composer text, matching the server's
 * `ParseDollarRefs` (shared cases: proto/testdata/session/chat_refs.json):
 * `$` at start of text or after whitespace/opening punctuation, then ASCII
 * letters, digits, `-` or `_`. Edge dashes/underscores are trimmed from the
 * slug, and a digit-led token only counts when it looks like an id (contains
 * `-`, at least 8 long), so prices stay plain text.
 */

/**
 * `#model-id` references in composer text. Mirrors the server parseModelRef:
 * a # at a word boundary followed by id characters (letters, digits, -, _, .)
 * with at least one letter, so numbers and IP addresses in tool output stay
 * plain text.
 */
data class ModelMention(
    val range: IntRange,
    val provider: String?,
    val modelId: String,
)

fun parseModelMentions(text: String): List<ModelMention> {
    val out = mutableListOf<ModelMention>()
    var i = 0
    while (i < text.length) {
        if (text[i] == '#' && (i == 0 || text[i - 1].isWhitespace())) {
            var j = i + 1
            while (j < text.length && (text[j].isLetterOrDigit() || text[j] in "-_.")) j++
            val id = text.substring(i + 1, j)
            if (j > i + 1 && id.any { it.isLetter() }) out += ModelMention(i until j, null, id)
            i = j
        } else {
            i++
        }
    }
    return out
}

data class ChatMention(
    val range: IntRange,
    val slug: String,
)

fun parseChatMentions(text: String): List<ChatMention> = SharedNative.chatRefs(text).map { (range, slug) -> ChatMention(range, slug) }

/**
 * Slash skill mentions `/skill-name` in composer text. Starts with `/` at
 * start of text or after whitespace, and extends across valid command chars.
 */
data class SkillMention(
    val range: IntRange,
    val name: String,
)

fun parseSkillMentions(text: String): List<SkillMention> {
    val out = mutableListOf<SkillMention>()
    var i = 0
    while (i < text.length) {
        if (text[i] == '/' && (i == 0 || text[i - 1].isWhitespace())) {
            var j = i + 1
            while (j < text.length && !text[j].isWhitespace() && text[j] !in trailingPunctuation) j++
            if (j > i + 1) {
                out += SkillMention(i until j, text.substring(i + 1, j))
            }
            i = j
        } else {
            i++
        }
    }
    return out
}

/**
 * A prompt sent from the desktop keeps no `@` in its text: the composer writes
 * the chip's label plus padding spaces, and the full path rides in the
 * message's `contextFiles`. Desktop parity (`message_bubble.rs`
 * `message_text_with_mentions`): find each context path's label or full path
 * in the text bounded by whitespace, drop the chip padding, and rebuild the
 * display text around the chip ranges so the bubble redraws the same pills.
 */
data class BubbleMentions(
    val text: String,
    val fileMentions: List<FileMention>,
    val modelMentions: List<ModelMention> = emptyList(),
    val skillMentions: List<SkillMention> = emptyList(),
    val chatMentions: List<ChatMention> = emptyList(),
)

/**
 * Desktop submit parity: a sent prompt carries the chip's label with the
 * composer's padding spaces instead of the raw `@path` — the full path rides
 * in `contextFiles` and the desktop bubble re-matches the label from there.
 * Skill (`/name`) and chat (`$slug`) mentions keep their plain text, which is
 * what the agent reads.
 */
fun sentPromptText(text: String): String {
    val mentions = parseFileMentions(text)
    if (mentions.isEmpty()) return text
    val out = StringBuilder()
    var cursor = 0
    for (m in mentions) {
        val start = m.range.first
        out.append(text, cursor, start)
        val prevWs = start == 0 || text[start - 1].isWhitespace()
        out.append(if (prevWs) "       " else "        ")
        out.append(m.label)
        out.append("  ")
        cursor = m.range.last + 1
    }
    out.append(text, cursor, text.length)
    return out.toString()
}

/** Convert a UTF-8 byte range into a Char index range, or null when the
 * range is out of bounds or splits a code point. */
fun byteRangeToIndexRange(
    text: String,
    startByte: Int,
    endByte: Int,
): IntRange? {
    fun toIndex(byte: Int): Int? {
        if (byte < 0) return null
        var bytes = 0
        var i = 0
        while (i < text.length) {
            if (bytes == byte) return i
            val cp = text.codePointAt(i)
            val w = Character.charCount(cp)
            val blen =
                when {
                    cp < 0x80 -> 1
                    cp < 0x800 -> 2
                    cp < 0x10000 -> 3
                    else -> 4
                }
            if (byte in (bytes + 1) until (bytes + blen)) return null
            bytes += blen
            i += w
        }
        return if (bytes == byte) text.length else null
    }
    val s = toIndex(startByte) ?: return null
    val e = toIndex(endByte) ?: return null
    if (e < s) return null
    return s until e
}

/** Server-resolved mentions -> bubble chips. Ranges are UTF-8 byte offsets
 * into display_text (see MessageMention); converted to Char ranges here.
 * File-comment chips are returned separately. */
fun bubbleMentionsFromResolved(
    displayText: String,
    mentions: List<ResolvedMention>,
): Pair<BubbleMentions, List<ResolvedMention>> {
    val comments = mentions.filter { it.kind == "file_comment" }
    val files = mutableListOf<FileMention>()
    val models = mutableListOf<ModelMention>()
    var skills: List<SkillMention> = emptyList()
    var chats: List<ChatMention> = emptyList()
    for (m in mentions) {
        if (m.kind == "file_comment") continue
        val range = byteRangeToIndexRange(displayText, m.start, m.end) ?: continue
        when {
            m.kind == "model" || m.path.startsWith("model:") -> {
                val ref = m.path.removePrefix("model:")
                val provider = ref.substringBefore(':', "").ifEmpty { null }
                models += ModelMention(range, provider, ref.substringAfter(':'))
            }

            m.kind == "skill" || m.path.startsWith("skill:") -> {
                skills = skills + SkillMention(range, m.path.removePrefix("skill:"))
            }

            m.kind == "chat" || m.path.startsWith("chat:") -> {
                chats = chats + ChatMention(range, m.path.removePrefix("chat:"))
            }

            m.kind == "image" || m.path.startsWith("image:") -> {
                Unit
            }

            else -> {
                files += FileMention(range, m.path)
            }
        }
    }
    return BubbleMentions(displayText, files, models, skills, chats) to comments
}

fun resolveBubbleMentions(
    content: String,
    contextFiles: List<String>,
): BubbleMentions {
    val (text, found) = SharedNative.bubbleMentions(content, contextFiles, streaming = true)
    val nonFile = listOf("skill:", "chat:", "image:", "model:")
    val models =
        found.mapNotNull { (range, path, _) ->
            val ref = path.removePrefix("model:").takeIf { it != path } ?: return@mapNotNull null
            val provider = ref.substringBefore(':', "").ifEmpty { null }
            ModelMention(range, provider, ref.substringAfter(':'))
        }
    return BubbleMentions(
        text,
        found.filter { (_, path, _) -> nonFile.none { path.startsWith(it) } }.map { (range, path, _) -> FileMention(range, path) },
        models,
    )
}

/**
 * Distinct mention paths, for the run request's `contextFiles`. Skills and
 * chat refs ride along as `skill:<name>` / `chat:<slug>` (desktop parity) so
 * sent messages can redraw them as chips; the server keeps them out of the
 * agent text. Slash words containing `/` are paths, not skills.
 */
fun mentionPaths(
    text: String,
    providerOf: (String) -> String? = { null },
): List<String> =
    (
        parseFileMentions(text).map { it.path } +
            parseSkillMentions(text).filter { '/' !in it.name }.map { "skill:${it.name}" } +
            parseChatMentions(text).map { "chat:${it.slug}" } +
            parseModelMentions(text).map {
                val provider = it.provider ?: providerOf(it.modelId)
                "model:" + (provider?.let { p -> p + ":" } ?: "") + it.modelId
            }
    ).distinct()

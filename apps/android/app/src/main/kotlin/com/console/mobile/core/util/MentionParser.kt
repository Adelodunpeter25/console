package com.console.mobile.core.util

/**
 * `@`-mention ranges in composer/bubble text. Desktop parity
 * (file_mention_chip.rs): a mention starts at `@` on a whitespace (or
 * text-start) boundary and runs to the next whitespace, so emails like
 * `a@b.com` never match.
 */
data class FileMention(val range: IntRange, val path: String) {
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


/**
 * `$` chat-ref ranges in composer text, matching the server's
 * `ParseDollarRefs` (shared cases: proto/testdata/session/chat_refs.json):
 * `$` at start of text or after whitespace/opening punctuation, then ASCII
 * letters, digits, `-` or `_`. Edge dashes/underscores are trimmed from the
 * slug, and a digit-led token only counts when it looks like an id (contains
 * `-`, at least 8 long), so prices stay plain text.
 */
data class ChatMention(val range: IntRange, val slug: String)

private fun isRefChar(c: Char) = c in 'a'..'z' || c in 'A'..'Z' || c in '0'..'9' || c == '_' || c == '-'

fun parseChatMentions(text: String): List<ChatMention> {
    val out = mutableListOf<ChatMention>()
    var i = 0
    while (i < text.length) {
        val boundary = i == 0 || text[i - 1].isWhitespace() || text[i - 1] in "([{<\"'"
        if (text[i] == '$' && boundary) {
            var j = i + 1
            while (j < text.length && isRefChar(text[j])) j++
            val slug = text.substring(i + 1, j).trim('-', '_')
            val digitLed = slug.firstOrNull()?.isDigit() == true
            if (slug.isNotEmpty() && !(digitLed && !(slug.contains('-') && slug.length >= 8))) {
                out += ChatMention(i until j, slug)
            }
            i = j
        } else {
            i++
        }
    }
    return out
}


/**
 * Slash skill mentions `/skill-name` in composer text. Starts with `/` at
 * start of text or after whitespace, and extends across valid command chars.
 */
data class SkillMention(val range: IntRange, val name: String)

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
data class BubbleMentions(val text: String, val fileMentions: List<FileMention>)

private fun isPastePath(path: String): Boolean =
    path.contains("/pastes/") ||
        path.trimEnd('/', '\\').substringAfterLast('/').startsWith("pasted-")

/** `pasted <N>` or `pasted <N,000> lines` label, bounded by whitespace. */
private fun findPasteLabel(from: Int, text: String): IntRange? {
    var i = from
    while (true) {
        val start = text.indexOf("pasted ", i)
        if (start < 0) return null
        if (start > 0 && !text[start - 1].isWhitespace()) { i = start + 1; continue }
        var end = start + "pasted ".length
        var digits = 0
        while (end < text.length && (text[end].isDigit() || text[end] == ',')) { end++; digits++ }
        if (digits > 0 && text.startsWith(" lines", end)) {
            end += " lines".length
            if (end >= text.length || text[end].isWhitespace()) return start until end
        }
        i = start + 1
    }
}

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

fun resolveBubbleMentions(content: String, contextFiles: List<String>): BubbleMentions {
    // (needle, path) pairs tried in order; pastes are matched by label pattern.
    val pills = mutableListOf<Pair<String, String>>()
    val pastes = mutableListOf<String>()
    for (path in contextFiles) {
        when {
            path.startsWith("skill:") || path.startsWith("chat:") || path.startsWith("image:") -> {}
            isPastePath(path) -> pastes += path
            else -> {
                val label = path.trimEnd('/', '\\').substringAfterLast('/').ifEmpty { path }
                pills += label to path
                pills += path to path
            }
        }
    }
    // A mobile-sent prompt keeps `@path` in its text; matching `@path` here
    // dedupes it against the same file arriving via `contextFiles`.
    for (m in parseFileMentions(content)) {
        pills += "@${m.path}" to m.path
        pills += "@${m.label}" to m.path
    }
    if (pills.isEmpty() && pastes.isEmpty()) return BubbleMentions(content, emptyList())

    val out = StringBuilder()
    val mentions = mutableListOf<FileMention>()
    var remaining = content
    var nextPaste = 0
    while (remaining.isNotEmpty()) {
        var earliest: Triple<Int, Int, Pair<String, String>>? = null
        val pasteRange = if (nextPaste < pastes.size) findPasteLabel(0, remaining) else null
        for ((needle, path) in pills) {
            if (needle.isEmpty()) continue
            var from = 0
            while (true) {
                val pos = remaining.indexOf(needle, from)
                if (pos < 0) break
                from = pos + 1
                val after = pos + needle.length
                val beforeOk = pos == 0 || remaining[pos - 1].isWhitespace()
                val afterOk = after >= remaining.length || remaining[after].isWhitespace()
                if (beforeOk && afterOk) {
                    val better = earliest == null ||
                        pos < earliest.first ||
                        (pos == earliest.first && needle.length > earliest.second - earliest.first)
                    if (better) earliest = Triple(pos, after, needle to path)
                    break
                }
            }
        }
        if (pasteRange != null && (earliest == null || pasteRange.first < earliest.first)) {
            if (pasteRange.first > 0) {
                val prefix = remaining.substring(0, pasteRange.first)
                if (prefix.isBlank() && out.isEmpty()) {
                    // Mention at start of message: drop the leading whitespace.
                } else if (prefix.isNotEmpty() && prefix.last().isWhitespace()) {
                    out.append(prefix.trimEnd(' '))
                    if (out.isNotEmpty() && !out.endsWith("\n")) out.append(' ')
                } else {
                    out.append(prefix)
                }
            }
            val label = remaining.substring(pasteRange.first, pasteRange.last + 1)
            val mentionStart = out.length
            out.append(label)
            mentions += FileMention(mentionStart until out.length, pastes[nextPaste])
            nextPaste++
            remaining = remaining.substring(pasteRange.last + 1)
            if (remaining.startsWith("  ")) {
                remaining = remaining.trimStart(' ')
                if (remaining.isNotEmpty()) out.append(' ')
            }
            continue
        }
        val (start, end, pill) = when (earliest) {
            null -> { out.append(remaining); break }
            else -> earliest
        }
        if (start > 0) {
            val prefix = remaining.substring(0, start)
            if (prefix.isBlank() && out.isEmpty()) {
                // Mention at start of message: drop the leading whitespace.
            } else if (prefix.isNotEmpty() && prefix.last().isWhitespace()) {
                out.append(prefix.trimEnd(' '))
                if (out.isNotEmpty() && !out.endsWith("\n")) out.append(' ')
            } else {
                out.append(prefix)
            }
        }
        val (needle, path) = pill
        val label = if (needle.startsWith("@")) path.trimEnd('/', '\\').substringAfterLast('/').ifEmpty { path } else needle
        val mentionStart = out.length
        out.append(label)
        mentions += FileMention(mentionStart until out.length, path)
        remaining = remaining.substring(end)
        if (remaining.startsWith("  ")) {
            remaining = remaining.trimStart(' ')
            if (remaining.isNotEmpty()) out.append(' ')
        }
    }
    return BubbleMentions(out.toString(), mentions)
}

/**
 * Distinct mention paths, for the run request's `contextFiles`. Skills and
 * chat refs ride along as `skill:<name>` / `chat:<slug>` (desktop parity) so
 * sent messages can redraw them as chips; the server keeps them out of the
 * agent text. Slash words containing `/` are paths, not skills.
 */
fun mentionPaths(text: String): List<String> =
    (parseFileMentions(text).map { it.path } +
        parseSkillMentions(text).filter { '/' !in it.name }.map { "skill:${it.name}" } +
        parseChatMentions(text).map { "chat:${it.slug}" }).distinct()

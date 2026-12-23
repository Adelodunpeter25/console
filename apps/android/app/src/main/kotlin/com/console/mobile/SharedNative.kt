package com.console.mobile

import java.nio.ByteBuffer
import java.nio.ByteOrder

/**
 * The logic both clients share, implemented once in Rust (`console-shared`)
 * and reached over JNI. The desktop imports the same crate directly, so a
 * diff, a pairing URL or a tool label cannot come out differently on the two.
 *
 * This is the *only* surface app code uses: the `external` functions are
 * private, and every public function checks [available] first.
 *
 * ### The library is optional at build time
 *
 * `libconsole_shared_android.so` is gitignored and built by `shared-native/build.sh`,
 * so a fresh clone, a JVM unit test, or a 32-bit ABI has none. [available] is
 * then false and every function here answers with its documented *inert*
 * value (`null`, empty, `false`) instead of throwing, which would take the
 * app down from class initialisation. CI asserts the library is packaged in
 * the release APK, so an inert build is a development condition, not
 * something users ship with.
 *
 * ### A stale library is detected, not trusted
 *
 * [EXPECTED_ABI] must equal the Rust `ABI_VERSION`. An APK carrying a `.so`
 * from a different commit reports a different number, [available] turns
 * false, and no symbol is called. That is the whole defence against a missing
 * or reshaped function, so bump both numbers together.
 */
object SharedNative {
    /** Must match `ABI_VERSION` in `shared-native/src/shared.rs`. */
    const val EXPECTED_ABI = 15

    /** Framed payloads start with `"CSHR"` and this version. */
    private const val MAGIC = 0x4353_4852
    private const val VERSION: Short = 1

    /** True when the library loaded *and* speaks the ABI this build expects. */
    val available: Boolean =
        try {
            System.loadLibrary("console_shared_android")
            abiVersion() == EXPECTED_ABI
        } catch (_: UnsatisfiedLinkError) {
            false
        }

    private external fun abiVersion(): Int

    private external fun extractHtmlTitle(html: String): String?

    private external fun closeHanging(text: String): String?

    private external fun formatContextWindow(tokens: Int): String?

    private external fun formatModelName(id: String): String?

    private external fun formatTokensPerSecond(rate: Double): String?

    private external fun formatSelectorLabel(selector: String): String?

    private external fun parsePairingUrl(raw: String): ByteArray?

    private external fun splitPairingLine(raw: String): ByteArray?

    private external fun hostPort(address: String): String?

    private external fun nativeIrohTunnel(nodeId: String): String?

    private external fun nativeResetIrohTunnel(nodeId: String)

    private external fun nativeParseReadFileOutput(raw: String): ByteArray?

    private external fun nativeGitBadgeTable(): ByteArray?

    private external fun nativeGitBadges(
        paths: Array<String>,
        statuses: Array<String>,
    ): ByteArray?

    private external fun nativeNormalizeBackendUrl(raw: String): String?

    private external fun nativeIrohNodeId(url: String): String?

    private external fun nativeIsFileLink(link: String): Boolean

    private external fun nativeIsKnownBareName(name: String): Boolean

    private external fun nativeStripLineSuffix(link: String): String?

    private external fun nativeParseLineSuffix(link: String): Int

    private external fun nativeResolveFileLink(
        link: String,
        cwd: String,
        project: String,
    ): String?

    private external fun nativeIsBareFileName(link: String): Boolean

    private external fun nativePlanFileLink(
        link: String,
        cwd: String,
        project: String,
    ): ByteArray?

    private external fun nativeClosestMatch(
        cwd: String,
        candidates: Array<String>,
    ): String?

    private external fun nativeParseChatRefs(text: String): ByteArray?

    private external fun nativeBubbleResolve(
        text: String,
        paths: Array<String>,
        streaming: Boolean,
    ): ByteArray?

    private external fun nativeDetectComposerTrigger(
        text: String,
        cursor: Int,
    ): ByteArray?

    private external fun nativeSlugifyTitle(title: String): String?

    private external fun nativeIsLargePaste(text: String): Boolean

    private external fun nativeToolArgumentPath(argumentsJson: String): String?

    private external fun nativeToolResultText(contentJson: String): String?

    private external fun nativeFormatCompactCount(count: Int): String?

    private external fun nativeChangeSummary(
        paths: Array<String>,
        additions: IntArray,
        deletions: IntArray,
    ): ByteArray?

    private external fun nativeFormatUsageAmount(
        value: Double,
        unit: String,
    ): String?

    private external fun nativeFormatUsageValue(
        used: Double,
        limit: Double,
        unit: String,
        percent: Double,
    ): String?

    private external fun nativeUsageLimitTone(
        status: String,
        percent: Double,
    ): Int

    private external fun nativeContextTone(
        percent: Double,
        thresholdRatio: Double,
    ): Int

    private external fun nativeRingTone(percent: Double): Int

    private external fun nativeFormatTimeAgo(
        timestampMs: Long,
        nowMs: Long,
        dateText: String,
    ): String?

    private external fun nativeUpdateIsNewer(
        candidate: Long,
        installed: Long,
    ): Boolean

    private external fun nativeCursorAdvance(
        current: Long,
        seq: Long,
    ): Long

    private external fun nativeCursorReset(seq: Long): Long

    private external fun nativeConfirmedOffline(
        failures: Int,
        windowMs: Long,
    ): Boolean

    private external fun nativeNextRetryDelayMs(currentMs: Long): Long

    private external fun nativeAcceptVersion(
        held: Long,
        incoming: Long,
    ): Boolean

    private external fun nativeIsOwnOrigin(
        origin: String,
        deviceId: String,
    ): Boolean

    private external fun nativeMessageSessionId(data: String): String?

    private external fun nativeBusIdleTimeoutSeconds(): Long

    private external fun nativeFaviconHost(url: String): String?

    private external fun nativeBaseName(path: String): String?

    private external fun nativeParentDir(path: String): String?

    private external fun nativeFolderDisplayName(path: String): String?

    private external fun nativePartitionSettled(
        settled: BooleanArray,
        timestamps: LongArray,
    ): ByteArray?

    private external fun nativeGroupByProject(
        keys: Array<String>,
        timestamps: LongArray,
        ids: Array<String>,
        createdAt: LongArray,
    ): ByteArray?

    // ── iroh ──────────────────────────────────────────────────────────────

    /**
     * The loopback `http://127.0.0.1:<port>` that reaches the server with this
     * iroh node ID, or null when the library is unavailable or the ID is
     * invalid. Idempotent per node ID; makes no network call itself.
     */
    fun irohTunnel(nodeId: String): String? = if (available) nativeIrohTunnel(nodeId) else null

    /**
     * Forget the cached tunnel for [nodeId] after a failed request, so the
     * next [irohTunnel] call binds a fresh port instead of retrying against
     * one that is dead. No-op when the native library is unavailable.
     */
    fun resetIrohTunnel(nodeId: String) {
        if (available) nativeResetIrohTunnel(nodeId)
    }

    // ── Text ──────────────────────────────────────────────────────────────

    /** The page title of an HTML document, cleaned for display, or null. */
    fun pageTitle(html: String): String? = if (available) extractHtmlTitle(html) else null

    /**
     * Repair a streaming Markdown tail so unfinished emphasis, code spans and
     * links render stably. Null when nothing hangs (the common case).
     */
    fun mendMarkdown(text: String): String? = if (available) closeHanging(text) else null

    // ── Tools ─────────────────────────────────────────────────────────────

    // Tool-call labels and kind classification moved server-side
    // (console.v1 ToolCall.label/kindFlags); nothing JNI-shared here.

    /** Shared read-file parser, returning `(line numbers, code body)`. */
    fun parseReadFileOutput(raw: String): Pair<String, String>? {
        val reader =
            (if (available) nativeParseReadFileOutput(raw) else null)?.let(::Reader)?.takeIf { it.valid }
                ?: return null
        return reader.str() to reader.str()
    }

    // ── Git badges ───────────────────────────────────────────────────────

    /**
     * How loudly a git badge reports itself. The rules live in
     * `console-shared`; each client maps a role to its own palette, so the
     * two cannot disagree about what a badge *means*.
     */
    enum class GitRole { SUCCESS, WARNING, DANGER, MUTED }

    /** A git badge as the shared rules describe it: the letter, and the role. */
    data class GitBadgeInfo(
        val label: String,
        val role: GitRole,
    )

    /** Every status code the shared rules know, by code. */
    private val gitBadgeTable: Map<String, GitBadgeInfo> by lazy {
        if (!available) emptyMap() else decodeGitBadgeTable(nativeGitBadgeTable())
    }

    /**
     * The badge for a git status code (`M`, `A`, `D`, `R`, `?`), or null when
     * the code has no badge — or when the shared library is missing, since the
     * rules live there.
     */
    fun gitBadge(code: String): GitBadgeInfo? = gitBadgeTable[code]

    /**
     * The badge for every path a changed file sits under: the file itself and
     * each folder above it, a folder carrying the strongest badge beneath it.
     *
     * [paths] and [statuses] are parallel arrays, one entry per changed file.
     */
    fun gitBadges(
        paths: List<String>,
        statuses: List<String>,
    ): Map<String, GitBadgeInfo> {
        if (!available || paths.size != statuses.size) return emptyMap()
        return decodeGitBadges(nativeGitBadges(paths.toTypedArray(), statuses.toTypedArray()))
    }

    private fun decodeGitBadgeTable(bytes: ByteArray?): Map<String, GitBadgeInfo> {
        val reader = bytes?.let(::Reader)?.takeIf { it.valid } ?: return emptyMap()
        val count = reader.u32()
        val table = HashMap<String, GitBadgeInfo>(count)
        repeat(count) {
            val code = reader.str()
            table[code] = reader.badge()
        }
        return table
    }

    private fun decodeGitBadges(bytes: ByteArray?): Map<String, GitBadgeInfo> {
        val reader = bytes?.let(::Reader)?.takeIf { it.valid } ?: return emptyMap()
        val count = reader.u32()
        val badges = HashMap<String, GitBadgeInfo>(count)
        repeat(count) {
            val path = reader.str()
            badges[path] = reader.badge()
        }
        return badges
    }

    // ── Formatting ────────────────────────────────────────────────────────

    fun contextWindow(tokens: Int): String? = if (available) formatContextWindow(tokens) else null

    fun modelName(id: String): String? = if (available) formatModelName(id) else null

    /** "42.1 tok/s", or null when the rate is missing, non-finite or not positive. */
    fun tokensPerSecond(rate: Double?): String? = if (available) formatTokensPerSecond(rate ?: Double.NaN) else null

    fun selectorLabel(selector: String): String? = if (available) formatSelectorLabel(selector) else null

    // ── Pairing ───────────────────────────────────────────────────────────

    data class Pairing(
        val baseUrl: String,
        val serverId: String,
        val code: String,
    )

    /**
     * Parse a pairing URL. [Result.failure] carries the user-facing reason, or
     * a generic one when the library is unavailable, so a paste is never
     * accepted without the strict parser having looked at it.
     */
    fun pairing(raw: String): Result<Pairing> {
        val bytes = if (available) parsePairingUrl(raw) else null
        val reader =
            bytes?.let(::Reader)?.takeIf { it.valid }
                ?: return Result.failure(IllegalStateException("Pairing is unavailable on this build."))
        return if (reader.u8() == 1) {
            Result.success(Pairing(reader.str(), reader.str(), reader.str()))
        } else {
            Result.failure(IllegalArgumentException(reader.str()))
        }
    }

    /** Split pasted text into `(address, code)`; `(raw, "")` when unavailable. */
    fun splitPairing(raw: String): Pair<String, String> {
        val reader =
            (if (available) splitPairingLine(raw) else null)?.let(::Reader)?.takeIf { it.valid }
                ?: return raw.trim() to ""
        return reader.str() to reader.str()
    }

    /** `host:port` for display; the input unchanged when unavailable. */
    fun displayHost(address: String): String = (if (available) hostPort(address) else null) ?: address

    // ── Diffs ─────────────────────────────────────────────────────────────

    enum class DiffKind { Context, Added, Removed }

    data class DiffLine(
        val kind: DiffKind,
        val text: String,
        val oldNo: Int?,
        val newNo: Int?,
    )

    data class Diff(
        val lines: List<DiffLine>,
        val added: Int,
        val removed: Int,
    ) {
        companion object {
            val EMPTY = Diff(emptyList(), 0, 0)
        }
    }

    data class FileDiff(
        val path: String,
        val diff: Diff,
    )

    /** Convert a server-parsed diff (console.v1.ParsedDiff) to the display model. */
    fun diffFromParsed(parsed: console.v1.ParsedDiff?): Diff {
        parsed ?: return Diff.EMPTY
        return Diff(
            lines =
                parsed.lines.map { line ->
                    DiffLine(
                        kind =
                            when (line.kind) {
                                console.v1.DiffLineKind.DIFF_LINE_KIND_ADDED -> DiffKind.Added
                                console.v1.DiffLineKind.DIFF_LINE_KIND_REMOVED -> DiffKind.Removed
                                else -> DiffKind.Context
                            },
                        text = line.text,
                        oldNo = line.old_no.takeIf { it > 0 },
                        newNo = line.new_no.takeIf { it > 0 },
                    )
                },
            added = parsed.added,
            removed = parsed.removed,
        )
    }

    /** Host side of an http(s) or bare URL; null when there is no remote host. */
    fun faviconHost(url: String): String? = if (available) nativeFaviconHost(url) else null

    // ── Backend URLs ──────────────────────────────────────────────────────

    fun normalizeBackendUrl(input: String): String? = if (available) nativeNormalizeBackendUrl(input) else null

    fun irohNodeId(url: String): String? = if (available) nativeIrohNodeId(url) else null

    // ── File links ────────────────────────────────────────────────────────

    fun isFileLink(link: String): Boolean = if (available) nativeIsFileLink(link) else false

    fun knownBareName(name: String): Boolean = if (available) nativeIsKnownBareName(name) else false

    fun strippedLineSuffix(path: String): String = if (available) nativeStripLineSuffix(path) ?: path else path

    /** The line a path points at, or null when it has no line suffix. */
    fun lineSuffix(path: String): Int? = if (available) nativeParseLineSuffix(path).takeIf { it > 0 } else null

    /** Resolve a workspace path against the session's working directory. */
    fun resolveFileLink(
        path: String,
        cwd: String?,
    ): String = if (available) nativeResolveFileLink(path, cwd.orEmpty(), "") ?: path else path

    fun isBareFileName(link: String): Boolean = if (available) nativeIsBareFileName(link) else false

    /** How a transcript file link opens, decided in shared code. */
    sealed class FileLinkPlan {
        /** Open this resolved path directly; the fs endpoints resolve it server-side. */
        data class Open(
            val path: String,
            val line: Int?,
        ) : FileLinkPlan()

        /** Search the server's project for the bare name; [fallback] when nothing matches. */
        data class Search(
            val name: String,
            val fallback: String,
            val line: Int?,
        ) : FileLinkPlan()
    }

    /**
     * Plan how to open a transcript file link: the same decision the desktop
     * makes, straight from `console-shared`. Null when the native library is
     * unavailable, in which case callers keep their local resolution path.
     */
    fun planFileLink(link: String, cwd: String?, project: String?): FileLinkPlan? =
        if (!available) {
            null
        } else {
            readFrame(nativePlanFileLink(link, cwd.orEmpty(), project.orEmpty()), null) {
                when (val kind = u8()) {
                    0 -> {
                        val line = i32()
                        FileLinkPlan.Open(str(), line.takeIf { it >= 0 })
                    }
                    1 -> {
                        val line = i32()
                        val name = str()
                        FileLinkPlan.Search(name, str(), line.takeIf { it >= 0 })
                    }
                    else -> error("unknown file link plan kind $kind")
                }
            }
        }

    /** Of same-named candidates, the one sharing the longest prefix with [cwd]. */
    fun closestMatch(
        cwd: String?,
        candidates: List<String>,
    ): String? = if (available) nativeClosestMatch(cwd.orEmpty(), candidates.toTypedArray()) else null

    // ── Composer ──────────────────────────────────────────────────────────

    enum class ComposerTriggerKind { SLASH, FILE, CHAT, MODEL }

    /** A trigger ending at the caret; [start] and [end] are Kotlin text indices. */
    data class ComposerTrigger(
        val kind: ComposerTriggerKind,
        val start: Int,
        val end: Int,
        val query: String,
    )

    /** `$ref` tokens as Kotlin text ranges paired with their slugs. */
    fun chatRefs(text: String): List<Pair<IntRange, String>> {
        if (!available) return emptyList()
        return readFrame(nativeParseChatRefs(text), emptyList()) {
            val count = u32()
            require(count >= 0 && count <= remaining() / 12)
            List(count) {
                val start = scalarToUtf16(text, u32())
                val end = scalarToUtf16(text, u32())
                (start until end) to str()
            }
        }
    }

    /** Bubble text with chip ranges for the context-file mentions found in it. */
    fun bubbleMentions(
        text: String,
        paths: List<String>,
        streaming: Boolean = false,
    ): Pair<String, List<Triple<IntRange, String, String>>> {
        if (!available) return text to emptyList()
        val bytes = nativeBubbleResolve(text, paths.toTypedArray(), streaming)
        return readFrame(bytes, text to emptyList()) {
            val resolved = str()
            val count = u32()
            require(count >= 0 && count <= remaining() / 12)
            val mentions =
                List(count) {
                    val start = scalarToUtf16(resolved, u32())
                    val end = scalarToUtf16(resolved, u32())
                    val path = str()
                    Triple(start until end, path, mentionLabel(path))
                }
            resolved to mentions
        }
    }

    fun composerTrigger(
        text: String,
        cursor: Int,
    ): ComposerTrigger? {
        if (!available) return null
        return readFrame(nativeDetectComposerTrigger(text, cursor), null) {
            val kind =
                when (u8()) {
                    0 -> ComposerTriggerKind.SLASH
                    1 -> ComposerTriggerKind.FILE
                    2 -> ComposerTriggerKind.CHAT
                    else -> ComposerTriggerKind.MODEL
                }
            val start = scalarToUtf16(text, u32())
            val end = scalarToUtf16(text, u32())
            require(end >= start)
            ComposerTrigger(kind, start, end, str())
        }
    }

    /** Whether pasted text is too large to inline; it is uploaded and sent as a file mention instead. */
    fun isLargePaste(text: String): Boolean = available && nativeIsLargePaste(text)

    /** Chat-title slug for a `$ref` typed from a session's title. */
    fun composerTriggerSlug(title: String): String = if (available) nativeSlugifyTitle(title) ?: title else title

    private fun mentionLabel(path: String): String =
        when {
            path.startsWith("skill:") -> "/" + path.removePrefix("skill:")
            path.startsWith("chat:") -> "$" + path.removePrefix("chat:")
            path.startsWith("image:") -> "[Image " + path.removePrefix("image:") + "]"
            path.startsWith("model:") -> "#" + path.removePrefix("model:")
            else -> path.trimEnd('/', '\\').substringAfterLast('/').substringAfterLast('\\')
        }

    // Frames carry Unicode scalar offsets; Compose indexes Kotlin strings.
    private fun scalarToUtf16(
        text: String,
        index: Int,
    ): Int {
        var scalars = 0
        var units = 0
        while (units < text.length && scalars < index) {
            val codePoint = text.codePointAt(units)
            val width = Character.charCount(codePoint)
            units += width
            scalars++
        }
        return units
    }

    // ── Tools ─────────────────────────────────────────────────────────────

    fun toolArgumentPath(argumentsJson: String): String? = if (available) nativeToolArgumentPath(argumentsJson) else null

    fun toolResultText(contentJson: String): String = if (available) nativeToolResultText(contentJson) ?: "" else ""

    // ── Counts, usage and time ────────────────────────────────────────────

    fun compactCount(n: Int): String = if (available) nativeFormatCompactCount(n) ?: n.toString() else n.toString()

    /** Distinct-file count with churn summed over every row. */
    fun changeTotals(
        paths: List<String>,
        additions: List<Int>,
        deletions: List<Int>,
    ): Triple<Int, Int, Int> {
        if (!available || paths.size != additions.size || paths.size != deletions.size) return Triple(0, 0, 0)
        return readFrame(
            nativeChangeSummary(paths.toTypedArray(), additions.toIntArray(), deletions.toIntArray()),
            Triple(0, 0, 0),
        ) {
            Triple(u32().coerceAtLeast(0), u32().coerceAtLeast(0), u32().coerceAtLeast(0))
        }
    }

    fun usageAmount(
        value: Double,
        unit: String,
    ): String = if (available) nativeFormatUsageAmount(value, unit).orEmpty() else ""

    fun usageValue(
        used: Double?,
        cap: Double?,
        unit: String,
        percent: Double,
    ): String = if (available) nativeFormatUsageValue(used ?: Double.NaN, cap ?: Double.NaN, unit, percent).orEmpty() else ""

    fun usageLimitTone(
        status: String?,
        percent: Double,
    ): Int = if (available) nativeUsageLimitTone(status.orEmpty(), percent) else 0

    fun usageContextTone(
        percent: Double,
        thresholdRatio: Double,
    ): Int = if (available) nativeContextTone(percent, thresholdRatio) else 0

    fun usageRingTone(percent: Double): Int = if (available) nativeRingTone(percent) else 0

    /** Age label for a session list row, falling back to its preformatted date. */
    fun timeAgo(
        timestampMs: Long,
        nowMs: Long,
        dateText: String,
    ): String = if (available) nativeFormatTimeAgo(timestampMs, nowMs, dateText) ?: dateText else dateText

    fun updateIsNewer(
        candidate: Long,
        installed: Long,
    ): Boolean = if (available) nativeUpdateIsNewer(candidate, installed) else false

    /** Advance a resume cursor; lower or missing sequence numbers are ignored. */
    fun cursorAdvance(
        current: Long?,
        seq: Long?,
    ): Long? {
        if (!available) return null
        return nativeCursorAdvance(current ?: -1, seq ?: -1).takeIf { it > 0 }
    }

    /** Replace a resume cursor; a zero sequence means there is none. */
    fun cursorReset(seq: Long): Long = if (available) nativeCursorReset(seq) else seq

    // ── Event bus ─────────────────────────────────────────────────────────

    /**
     * Whether a server that has failed [failures] times over [windowMs] is
     * offline. Without the library this answers false, so a server shows as
     * reconnecting rather than being called down by mistake.
     */
    fun confirmedOffline(
        failures: Int,
        windowMs: Long,
    ): Boolean = if (available) nativeConfirmedOffline(failures, windowMs) else false

    /** The delay after the current one; doubles up to the shared ceiling. */
    fun nextRetryDelayMs(currentMs: Long): Long = if (available) nativeNextRetryDelayMs(currentMs) else currentMs

    /** Apply an event only when [incoming] is newer than [held], the last one applied. */
    fun acceptVersion(
        held: Long?,
        incoming: Long,
    ): Boolean = if (available) nativeAcceptVersion(held ?: -1L, incoming) else true

    /** Whether this device wrote the event, so applying it would echo a local change. */
    fun isOwnOrigin(
        origin: String?,
        deviceId: String?,
    ): Boolean = if (available) nativeIsOwnOrigin(origin.orEmpty(), deviceId.orEmpty()) else false

    /** The chat a message event belongs to, or null when the payload does not say. */
    fun messageSessionId(data: String?): String? = if (available && data != null) nativeMessageSessionId(data) else null

    /** How long the bus may stay silent before its socket is treated as dead. */
    fun busIdleTimeoutSeconds(): Long = if (available) nativeBusIdleTimeoutSeconds() else 45L

    // ── Paths ─────────────────────────────────────────────────────────────

    fun baseName(path: String): String = if (available) nativeBaseName(path).orEmpty() else ""

    fun parentDir(path: String): String = if (available) nativeParentDir(path).orEmpty() else ""

    fun folderDisplayName(path: String): String = if (available) nativeFolderDisplayName(path).orEmpty() else ""

    // ── Session lists ─────────────────────────────────────────────────────

    /** Session indices in list order, then settled ones newest first. */
    fun partitionSettled(
        flags: List<Boolean>,
        timestamps: List<Long>,
    ): Pair<List<Int>, List<Int>> {
        // JVM fixture tests have no native library; keep their fallback here so
        // production and the tests use the same result shape.
        val fallback =
            flags.indices.filter { !flags[it] } to
                flags.indices
                    .filter { flags[it] }
                    .sortedByDescending { timestamps.getOrElse(it) { 0 } }
        if (!available || flags.size != timestamps.size) return fallback
        return readFrame(nativePartitionSettled(flags.toBooleanArray(), timestamps.toLongArray()), fallback) {
            val activeCount = u32()
            val settledCount = u32()
            require(activeCount >= 0 && settledCount >= 0 && activeCount + settledCount <= remaining() / 4)
            val active = List(activeCount) { u32() }
            val settled = List(settledCount) { u32() }
            active to settled
        }
    }

    /** Session indices by project section, ordered by project creation time. */
    fun groupByProject(
        keys: List<String?>,
        timestamps: List<Long>,
        ids: List<String>,
        createdAt: List<Long>,
    ): List<Pair<String?, List<Int>>> {
        // Same JVM fallback rationale as partitionSettled.
        val createdById = ids.zip(createdAt).toMap()
        val fallback =
            linkedMapOf<String?, MutableList<Int>>()
                .apply { keys.indices.forEach { getOrPut(keys[it]) { mutableListOf() }.add(it) } }
                .map { (key, positions) ->
                    key to positions.sortedByDescending { timestamps.getOrElse(it) { 0 } }
                }.sortedWith(
                    compareBy<Pair<String?, List<Int>>> { it.first == null }
                        .thenByDescending { it.first?.let(createdById::get) ?: Long.MIN_VALUE }
                        .thenBy { it.first.orEmpty() },
                )
        if (!available || keys.size != timestamps.size) return fallback
        return readFrame(
            nativeGroupByProject(
                keys.map { it.orEmpty() }.toTypedArray(),
                timestamps.toLongArray(),
                ids.toTypedArray(),
                createdAt.toLongArray(),
            ),
            fallback,
        ) {
            val sections = u32()
            require(sections >= 0)
            List(sections) {
                val key = str().ifEmpty { null }
                val count = u32()
                require(count >= 0 && count <= remaining() / 4)
                key to List(count) { u32() }
            }
        }
    }

    /** Decode a framed body, returning [fallback] for a missing or malformed frame. */
    private inline fun <T> readFrame(
        bytes: ByteArray?,
        fallback: T,
        read: Reader.() -> T,
    ): T {
        val reader = bytes?.let(::Reader)?.takeIf { it.valid } ?: return fallback
        return runCatching { read(reader) }.getOrDefault(fallback)
    }

    /** Big-endian reader over a framed payload; [valid] is false on a bad preamble. */
    private class Reader(
        bytes: ByteArray,
    ) {
        private val buffer = ByteBuffer.wrap(bytes).order(ByteOrder.BIG_ENDIAN)
        val valid: Boolean =
            bytes.size >= 6 && buffer.int == MAGIC && buffer.short == VERSION

        fun remaining(): Int = buffer.remaining()

        fun u8(): Int {
            require(remaining() >= 1)
            return buffer.get().toInt() and 0xFF
        }

        fun i32(): Int {
            require(remaining() >= 4)
            return buffer.int
        }

        fun u32(): Int {
            require(remaining() >= 4)
            return buffer.int
        }

        fun str(): String {
            val size = u32()
            require(size >= 0 && size <= remaining())
            val bytes = ByteArray(size)
            buffer.get(bytes)
            return String(bytes, Charsets.UTF_8)
        }

        fun badge(): GitBadgeInfo {
            val label = str()
            val role =
                when (u8()) {
                    0 -> GitRole.SUCCESS
                    1 -> GitRole.WARNING
                    2 -> GitRole.DANGER
                    else -> GitRole.MUTED
                }
            return GitBadgeInfo(label, role)
        }
    }
}

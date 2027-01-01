package com.console.mobile.core.util

import com.console.mobile.SharedNative
import console.v1.GitFileEntry
import console.v1.GitStatusSummary
import console.v1.SessionFileChange

/** One changed file in the flat changes list. */
data class ChangesRow(
    val key: String,
    val path: String,
    val name: String,
    val rel: String,
    val status: String,
    val additions: Int,
    val deletions: Int,
    val turnIndex: Int = 0,
    val iconKey: String? = null,
)

fun dirOf(path: String): String = SharedNative.parentDir(path)

fun baseOf(path: String): String = SharedNative.baseName(path)

fun stripRepoPrefix(
    path: String,
    repoPath: String?,
): String {
    if (!repoPath.isNullOrEmpty() && path.startsWith("$repoPath/")) return path.substring(repoPath.length + 1)
    return path
}

data class ChangeTotals(
    val files: Int,
    val additions: Int,
    val deletions: Int,
) {
    /**
     * Nothing to draw in the pill: no files, or files whose churn cannot be
     * counted. A binary file reports neither count, so the ring had no arcs and
     * both numbers were omitted, leaving an empty pill that read as broken. An
     * empty file, or one changed only by a rename or mode change, is the same.
     * The file list still shows them; only the pill steps aside.
     */
    val isDrawable: Boolean get() = files > 0 && (additions > 0 || deletions > 0)
}

/**
 * Totals for a changes summary: one file per unique path (a file edited over
 * several turns is still one file), with the churn summed across every row.
 */
fun changeSummary(changes: List<SessionFileChange>): ChangeTotals {
    val totals =
        SharedNative.changeTotals(
            changes.map { it.path },
            changes.map { it.additions },
            changes.map { it.deletions },
        )
    return ChangeTotals(totals.first, totals.second, totals.third)
}

/**
 * Totals for the selected file list — the working tree, or one commit.
 *
 * One file per unique path (a path touched twice is still one file), with the
 * churn summed. The composer pill and the Changes screen read the same list, so
 * this is the only place the numbers are derived.
 */
fun fileChangeTotals(summary: GitStatusSummary?): ChangeTotals =
    ChangeTotals(
        files = summary?.total_files ?: 0,
        additions = summary?.total_additions ?: 0,
        deletions = summary?.total_deletions ?: 0,
    )

fun fileChangeTotals(files: List<GitFileEntry>): ChangeTotals {
    val totals =
        SharedNative.changeTotals(
            files.map { it.path },
            files.map { it.additions ?: 0 },
            files.map { it.deletions ?: 0 },
        )
    return ChangeTotals(totals.first, totals.second, totals.third)
}

/** 999 -> "999", 4279 -> "4.3k", 1_250_000 -> "1.3M"; one decimal, no trailing ".0". */
fun formatCompactCount(n: Int): String = SharedNative.compactCount(n)

/** One arc of a ring: start and length as fractions of the circle, 0.0 at 12 o'clock. */
data class RingSpan(
    val start: Float,
    val len: Float,
)

/**
 * Splits a circle between parts sized by weights, one span per weight in order.
 * A zero weight gets an empty span. With two or more non-zero parts a gap
 * separates them and each keeps at least [min], so a tiny share stays visible;
 * a single part fills the whole circle.
 */
fun splitRing(
    weights: List<Float>,
    gap: Float,
    min: Float,
): List<RingSpan> {
    val live = weights.count { it > 0f }
    val spans = MutableList(weights.size) { RingSpan(0f, 0f) }
    if (live == 0) return spans
    if (live == 1) {
        spans[weights.indexOfFirst { it > 0f }] = RingSpan(0f, 1f)
        return spans
    }
    val total = weights.filter { it > 0f }.sum()
    val usable = 1f - gap * live
    val lens = weights.map { if (it > 0f) maxOf(it / total * usable, min) else 0f }
    val scale = usable / lens.sum()
    var cursor = gap / 2f
    lens.forEachIndexed { i, len ->
        if (len > 0f) {
            val scaled = len * scale
            spans[i] = RingSpan(cursor, scaled)
            cursor += scaled + gap
        }
    }
    return spans
}

/**
 * The same row model, built from git's file entries: the working tree or one
 * commit. Git reports absolute paths, so each is made repo-relative first —
 * otherwise the folder hint would spell out the whole checkout path.
 *
 * A pure rename carries no line counts; both stay 0 and the badge omits itself.
 */
fun gitChangeRows(
    files: List<GitFileEntry>,
    repoPath: String?,
): List<ChangesRow> =
    files.distinctBy { it.path }.map { f ->
        val rel = stripRepoPrefix(f.path, repoPath)
        ChangesRow(
            key = "file:${f.path}",
            path = f.path,
            name = baseOf(rel),
            rel = rel,
            status = f.status,
            additions = f.additions ?: 0,
            deletions = f.deletions ?: 0,
            iconKey = f.icon_key,
        )
    }

/** The last two folders of a repo-relative path, for the dim hint beside a file name; "" at the repo root. */
fun parentLabel(rel: String): String {
    val dir = dirOf(rel)
    if (dir.isEmpty()) return ""
    return dir.split('/').takeLast(2).joinToString("/") + "/"
}

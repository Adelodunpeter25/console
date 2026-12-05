package com.console.mobile.core.util

import com.console.mobile.SharedNative
import console.v1.UsageLimit

// The server derives status, used_percent and reset_label for every limit
// (see ToProtoReport in the Go server); these helpers are dumb renderers of
// those fields and must not re-derive them from raw fractions.

fun usageStatusColor(status: String?): String = when (status) {
    "exhausted" -> "#f87171"
    "warning" -> "#fbbf24"
    "ok" -> "#34d399"
    else -> "#71717a"
}

fun statusForLimit(limit: UsageLimit): String? = limit.status?.takeIf { it.isNotBlank() }

fun colorForLimit(limit: UsageLimit): String = usageStatusColor(statusForLimit(limit))

/** Bar percentage 0..100, computed by the server. */
fun getBarPercent(limit: UsageLimit): Double =
    limit.amount?.used_percent?.coerceIn(0.0, 100.0) ?: 0.0

fun getUsedPercent(limit: UsageLimit): Int? =
    limit.amount?.used_percent?.let { Math.round(it).toInt() }

/** Severity of a meter, mapped to a colour by the UI. */
enum class UsageTone { Normal, Warning, Danger }

private fun tone(code: Int): UsageTone = when (code) {
    1 -> UsageTone.Warning
    2 -> UsageTone.Danger
    else -> UsageTone.Normal
}

/** Token counts as the desktop's context tile writes them: 842, 12.4k, 1.0M. */
fun formatTokens(value: Long): String = SharedNative.usageAmount(value.toDouble(), "tokens")

fun formatContextUsage(usedTokens: Long, contextWindow: Long): String =
    "${formatTokens(usedTokens)}/${formatTokens(contextWindow)}"

/** Percent used for a limit, 0..100, computed by the server. */
fun usedPercent(limit: UsageLimit): Double = getBarPercent(limit)

fun formatUsageAmount(value: Double, unit: String): String = SharedNative.usageAmount(value, unit)

/** The right-hand value on a limit row: "3.2h/5.0h", "812 used", or just "42%". */
fun formatUsageValue(limit: UsageLimit, percent: Double): String = SharedNative.usageValue(
    limit.amount?.used,
    limit.amount?.limit,
    limit.amount?.unit.orEmpty(),
    percent,
)

/** Limit severity: driven by the server's status, with the bar percent as backup. */
fun limitTone(limit: UsageLimit, percent: Double): UsageTone =
    tone(SharedNative.usageLimitTone(limit.status, percent))

/** Context severity: danger at the server's compaction threshold, warning from 50%. */
fun contextTone(percent: Double, thresholdRatio: Double): UsageTone =
    tone(SharedNative.usageContextTone(percent, thresholdRatio))

/**
 * Footer ring colour. Desktop's ring (usage_meter.rs) turns amber at 80% and red
 * at 95%, a different rule from the context bar inside its panel; this follows
 * the ring so the two glyphs match.
 */
fun ringTone(percent: Double): UsageTone = tone(SharedNative.usageRingTone(percent))

/** Reset text for a row: the server-computed countdown, verbatim. */
fun usageResetLabel(limit: UsageLimit): String? =
    limit.window?.reset_label?.takeIf { it.isNotBlank() }

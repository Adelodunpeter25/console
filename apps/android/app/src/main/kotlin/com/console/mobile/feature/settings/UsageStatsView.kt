package com.console.mobile.feature.settings

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.console.mobile.ui.components.common.new.MeterBar
import com.console.mobile.ui.components.common.new.Note
import com.console.mobile.ui.components.common.new.Section
import com.console.mobile.ui.components.common.new.SectionDivider
import com.console.mobile.ui.theme.NewTheme
import console.v1.UsageBucket
import console.v1.UsageStats
import console.v1.UsageTotals

private val ChartHeight = 120.dp
private val CacheRead = Color(0xFFE2795B)
private val CacheWrite = Color(0xFF5B9BE2)
private val InputColor = Color(0xFF7BC47F)
private val OutputColor = Color(0xFFD9B44A)

internal fun formatTokens(v: Long): String =
    when {
        v >= 1_000_000_000L -> "%.1fB".format(v / 1e9)
        v >= 1_000_000L -> "%.1fM".format(v / 1e6)
        v >= 1_000L -> "%.1fK".format(v / 1e3)
        else -> v.toString()
    }

/** Segmented pill control shared by the Limits | Usage switch and the day-range picker. */
@Composable
internal fun UsageSegmented(
    options: List<String>,
    selected: Int,
    onSelect: (Int) -> Unit,
    modifier: Modifier = Modifier,
) {
    Row(
        modifier = modifier.clip(RoundedCornerShape(10.dp)).background(Color.White.copy(alpha = 0.08f)).padding(3.dp),
    ) {
        options.forEachIndexed { i, label ->
            val active = i == selected
            Box(
                modifier =
                    Modifier
                        .weight(1f)
                        .clip(RoundedCornerShape(8.dp))
                        .background(if (active) Color.White.copy(alpha = 0.16f) else Color.Transparent)
                        .clickable { onSelect(i) }
                        .padding(vertical = 7.dp),
                contentAlignment = Alignment.Center,
            ) {
                Text(
                    label,
                    color = if (active) NewTheme.TextPrimary else NewTheme.TextSecondary,
                    fontSize = 13.sp,
                    fontWeight = FontWeight.Medium,
                )
            }
        }
    }
}

@Composable
internal fun UsageStatsContent(
    stats: UsageStats?,
    loading: Boolean,
    error: String?,
    days: Int,
    onDays: (Int) -> Unit,
) {
    val ranges = listOf(7, 30, 90)
    UsageSegmented(
        options = ranges.map { "$it days" },
        selected = ranges.indexOf(days).coerceAtLeast(0),
        onSelect = { onDays(ranges[it]) },
        modifier = Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 8.dp),
    )
    val totals = stats?.totals
    when {
        error != null && stats == null -> Section("Usage") { Note(error) }
        stats == null || totals == null -> Section("Usage") { Note(if (loading) "Loading usage..." else "No usage data yet.") }
        totals.runs == 0 -> Section("Usage") { Note("No runs recorded in this range yet. Usage is counted from new runs.") }
        else -> {
            Section("Overview") {
                StatRow("Processed tokens", formatTokens(totals.processed), "${totals.turns} turns · ${totals.runs} runs")
                SectionDivider()
                StatRow("Cached input", formatTokens(totals.cache_read), "%.1f%% hit rate".format(totals.hit_rate))
                SectionDivider()
                StatRow("Uncached input", formatTokens(totals.input), "${formatTokens(totals.cache_write)} cache writes")
                SectionDivider()
                StatRow("Output", formatTokens(totals.output), "generated")
                SectionDivider()
                StatRow("Cache misses", totals.miss_turns.toString(), "${totals.cold_misses} cold")
            }
            Section("Daily tokens") {
                DailyChart(stats.daily)
            }
            Section("By provider") {
                stats.providers.forEachIndexed { i, b ->
                    if (i > 0) SectionDivider()
                    ShareRow(b.key, b)
                }
            }
            Section("By model") {
                stats.models.forEachIndexed { i, b ->
                    if (i > 0) SectionDivider()
                    ShareRow(b.key, b, sub = "${b.totals?.runs ?: 0} runs · %.1f%% hit rate".format(b.totals?.hit_rate ?: 0.0))
                }
            }
        }
    }
}

@Composable
private fun StatRow(
    label: String,
    value: String,
    sub: String,
) {
    Row(modifier = Modifier.fillMaxWidth().padding(horizontal = 18.dp, vertical = 12.dp), verticalAlignment = Alignment.CenterVertically) {
        Column(modifier = Modifier.weight(1f)) {
            Text(label, color = NewTheme.TextPrimary, fontSize = 15.sp)
            Text(sub, color = NewTheme.TextMuted, fontSize = 12.sp, modifier = Modifier.padding(top = 2.dp))
        }
        Text(value, color = NewTheme.TextPrimary, fontSize = 17.sp, fontWeight = FontWeight.SemiBold)
    }
}

@Composable
private fun ShareRow(
    name: String,
    bucket: UsageBucket,
    sub: String? = null,
) {
    val t: UsageTotals = bucket.totals ?: UsageTotals()
    Column(modifier = Modifier.fillMaxWidth().padding(horizontal = 18.dp, vertical = 12.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(
                name,
                color = NewTheme.TextPrimary,
                fontSize = 15.sp,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f).padding(end = 8.dp),
            )
            Text("${formatTokens(t.processed)} · %.1f%%".format(bucket.share), color = NewTheme.TextSecondary, fontSize = 13.sp)
        }
        if (sub != null) Text(sub, color = NewTheme.TextMuted, fontSize = 12.sp, modifier = Modifier.padding(top = 2.dp))
        MeterBar(bucket.share, CacheRead, modifier = Modifier.padding(top = 8.dp), height = 5.dp)
    }
}

@Composable
private fun DailyChart(daily: List<UsageBucket>) {
    val max = daily.maxOfOrNull { (it.totals?.processed ?: 0L) + (it.totals?.output ?: 0L) }?.coerceAtLeast(1L) ?: 1L
    Column(modifier = Modifier.fillMaxWidth().padding(horizontal = 18.dp, vertical = 14.dp)) {
        Row(
            modifier = Modifier.fillMaxWidth().height(ChartHeight),
            horizontalArrangement = Arrangement.spacedBy(3.dp),
            verticalAlignment = Alignment.Bottom,
        ) {
            daily.forEach { b ->
                val t = b.totals ?: UsageTotals()
                Column(modifier = Modifier.weight(1f).clip(RoundedCornerShape(topStart = 2.dp, topEnd = 2.dp))) {
                    listOf(t.output to OutputColor, t.input to InputColor, t.cache_write to CacheWrite, t.cache_read to CacheRead).forEach { (v, c) ->
                        if (v > 0) Box(modifier = Modifier.fillMaxWidth().height(ChartHeight * (v.toFloat() / max)).background(c))
                    }
                }
            }
        }
        Row(modifier = Modifier.padding(top = 10.dp), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            listOf("Cache read" to CacheRead, "Cache write" to CacheWrite, "Input" to InputColor, "Output" to OutputColor).forEach { (n, c) ->
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Box(modifier = Modifier.size(8.dp).clip(RoundedCornerShape(2.dp)).background(c))
                    Text(n, color = NewTheme.TextMuted, fontSize = 11.sp, modifier = Modifier.padding(start = 4.dp))
                }
            }
        }
    }
}

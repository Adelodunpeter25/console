package com.console.mobile.feature.home

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.unit.dp
import com.console.mobile.ui.components.common.new.SkeletonBlock
import com.console.mobile.ui.theme.NewTheme

/** Loading placeholder for the Home list, matching [SessionSectionHeader] and [SessionRow]. */
@Composable
internal fun HomeSkeleton(sections: List<Int> = listOf(3, 2)) {
    Column(modifier = Modifier.fillMaxWidth()) {
        sections.forEachIndexed { sIdx, rows ->
            SkeletonBlock(
                width = 64.dp,
                height = 12.dp,
                radius = 4.dp,
                modifier = Modifier.padding(start = 4.dp, top = if (sIdx == 0) 12.dp else 22.dp, bottom = 10.dp),
            )
            repeat(rows) { SkeletonSessionRow() }
        }
    }
}

@Composable
private fun SkeletonSessionRow() {
    Row(
        modifier = Modifier.fillMaxWidth().padding(horizontal = 4.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(
            modifier =
                Modifier
                    .padding(end = 14.dp)
                    .size(20.dp)
                    .clip(CircleShape)
                    .background(NewTheme.Skeleton),
        )
        Column(modifier = Modifier.weight(1f).padding(end = 10.dp)) {
            SkeletonBlock(modifier = Modifier.fillMaxWidth(0.62f), height = 15.dp, radius = 5.dp)
            SkeletonBlock(modifier = Modifier.padding(top = 6.dp).fillMaxWidth(0.4f), height = 11.dp, radius = 4.dp)
        }
        SkeletonBlock(width = 24.dp, height = 11.dp, radius = 4.dp)
    }
}

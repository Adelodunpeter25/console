package com.console.mobile.feature.settings

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.console.mobile.AppContainer
import com.console.mobile.core.util.formatTimeAgo
import com.console.mobile.data.account.AccountSkill
import com.console.mobile.data.account.AccountSkills
import com.console.mobile.ui.components.ConfirmButton
import com.console.mobile.ui.components.common.new.ActionButton
import com.console.mobile.ui.components.common.new.ActionButtonKind
import com.console.mobile.ui.components.common.new.BaseSheet
import com.console.mobile.ui.components.common.new.PageBottomPadding
import com.console.mobile.ui.components.common.new.PageHeader
import com.console.mobile.ui.components.common.new.PageHeaderHeight
import com.console.mobile.ui.components.common.new.ProvideHazeState
import com.console.mobile.ui.components.common.new.Section
import com.console.mobile.ui.components.common.new.SectionCard
import com.console.mobile.ui.components.common.new.SectionDivider
import com.console.mobile.ui.components.confirmAlert
import com.console.mobile.ui.theme.ConsoleMonoFamily
import com.console.mobile.ui.theme.NewTheme
import dev.chrisbanes.haze.hazeSource
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.ChevronRight
import kotlinx.coroutines.launch

/** The account's personal skills: the list, and one skill to read or delete. */
@Composable
fun SkillsPage(
    skills: AccountSkills,
    refreshing: Boolean,
    onRefresh: () -> Unit,
    onBack: () -> Unit,
    onChanged: () -> Unit,
) {
    var openKey by remember { mutableStateOf<String?>(null) }
    var error by remember { mutableStateOf<String?>(null) }
    val open = skills.skills.firstOrNull { it.key == openKey }

    fun act(
        key: String,
        action: String,
    ) {
        AppContainer.actionScope.launch {
            runCatching { AppContainer.accountRepository.skillAction(key, action) }.onFailure { error = it.message }
            openKey = null
            onChanged()
        }
    }

    fun dismissImport() {
        AppContainer.actionScope.launch {
            runCatching { AppContainer.accountRepository.dismissSkillImport() }
            onChanged()
        }
    }

    if (open != null) {
        BackHandler { openKey = null }
        SkillDetails(
            skill = open,
            total = skills.serversTotal,
            onBack = { openKey = null },
            onDelete = {
                confirmAlert(
                    "Delete ${open.name}?",
                    "It is removed from your account and from the copies on your servers. You can restore it for 30 days.",
                    listOf(
                        ConfirmButton("Cancel", cancel = true),
                        ConfirmButton("Delete", destructive = true) { act(open.key, "delete") },
                    ),
                )
            },
        )
        return
    }

    ProvideHazeState { hazeState ->
        Box(Modifier.fillMaxSize().background(NewTheme.Background)) {
            PullToRefreshBox(isRefreshing = refreshing, onRefresh = onRefresh, modifier = Modifier.fillMaxSize()) {
                Column(
                    Modifier
                        .fillMaxSize()
                        .hazeSource(state = hazeState)
                        .verticalScroll(rememberScrollState())
                        .padding(horizontal = 16.dp)
                        .padding(top = PageHeaderHeight, bottom = PageBottomPadding),
                ) {
                    Text(
                        "Your personal skills, kept on your account and copied to every server. Skills inside a project stay with that project.",
                        color = NewTheme.TextSecondary,
                        fontSize = 13.sp,
                        modifier = Modifier.padding(horizontal = 4.dp, vertical = 8.dp),
                    )
                    error?.let { Text(it, color = NewTheme.Danger, fontSize = 13.sp, modifier = Modifier.padding(start = 4.dp, bottom = 8.dp)) }
                    Section("Skills") {
                        if (skills.skills.isEmpty()) {
                            Text(
                                "No skills yet. Add one to ~/.agents/skills on any server.",
                                color = NewTheme.TextSecondary,
                                fontSize = 14.sp,
                                modifier = Modifier.padding(18.dp),
                            )
                        }
                        skills.skills.forEachIndexed { i, s ->
                            if (i > 0) SectionDivider()
                            Row(
                                Modifier.fillMaxWidth().clickable { openKey = s.key }.padding(horizontal = 18.dp, vertical = 14.dp),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Column(Modifier.weight(1f)) {
                                    Text(s.name, color = NewTheme.TextPrimary, fontSize = 16.sp, fontWeight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                    val line =
                                        if (s.serversSynced >= skills.serversTotal) {
                                            s.description
                                        } else {
                                            "${s.description} · on ${s.serversSynced} of ${skills.serversTotal} servers"
                                        }
                                    Text(line, color = NewTheme.TextSecondary, fontSize = 13.sp, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.padding(top = 2.dp))
                                }
                                Icon(TablerIcons.Outline.ChevronRight, contentDescription = null, tint = NewTheme.TextMuted, modifier = Modifier.size(20.dp))
                            }
                        }
                    }
                    if (skills.deleted.isNotEmpty()) {
                        Column(Modifier.padding(top = 20.dp)) {
                            Section("Recently deleted") {
                                skills.deleted.forEachIndexed { i, d ->
                                    if (i > 0) SectionDivider()
                                    Row(Modifier.fillMaxWidth().padding(horizontal = 18.dp, vertical = 14.dp), verticalAlignment = Alignment.CenterVertically) {
                                        Column(Modifier.weight(1f)) {
                                            Text(d.name, color = NewTheme.TextPrimary, fontSize = 16.sp, fontWeight = FontWeight.Medium)
                                            Text("Restorable for 30 days", color = NewTheme.TextSecondary, fontSize = 13.sp, modifier = Modifier.padding(top = 2.dp))
                                        }
                                        Text(
                                            "Restore",
                                            color = NewTheme.Accent,
                                            fontSize = 14.sp,
                                            fontWeight = FontWeight.Medium,
                                            modifier = Modifier.clickable { act(d.key, "restore") }.padding(8.dp),
                                        )
                                    }
                                }
                            }
                        }
                    }
                }
            }
            PageHeader(title = "Skills", blurred = true, onBack = onBack, modifier = Modifier.align(Alignment.TopCenter))
        }
    }

    skills.import?.let { import ->
        BaseSheet(onDismiss = ::dismissImport, title = "Found skills on your servers") {
            Text(
                "${import.added.size + import.conflicts.size} skills were already on your servers. They are now on your account and copied to every server.",
                color = NewTheme.TextSecondary,
                fontSize = 14.sp,
            )
            import.conflicts.forEach {
                Text(
                    "${it.name} was different on two servers. Kept the newest, from ${it.from}.",
                    color = NewTheme.TextSecondary,
                    fontSize = 13.sp,
                    modifier = Modifier.padding(top = 8.dp),
                )
            }
            ActionButton(
                text = "Got it",
                onClick = ::dismissImport,
                kind = ActionButtonKind.Primary,
                modifier = Modifier.fillMaxWidth().padding(top = 20.dp),
            )
        }
    }
}

@Composable
private fun SkillDetails(
    skill: AccountSkill,
    total: Int,
    onBack: () -> Unit,
    onDelete: () -> Unit,
) {
    ProvideHazeState { hazeState ->
        Box(Modifier.fillMaxSize().background(NewTheme.Background)) {
            Column(
                Modifier
                    .fillMaxSize()
                    .hazeSource(state = hazeState)
                    .verticalScroll(rememberScrollState())
                    .padding(horizontal = 16.dp)
                    .padding(top = PageHeaderHeight, bottom = PageBottomPadding),
            ) {
                Section("Skill") {
                    SectionCard {
                        Fact("Version", skill.version.toString())
                        SectionDivider()
                        Fact("Last changed", formatTimeAgo(skill.updatedAt) + if (skill.updatedBy.isNotBlank()) " · ${skill.updatedBy}" else "")
                        SectionDivider()
                        Fact("Servers", "${skill.serversSynced} of $total")
                    }
                }
                Column(Modifier.padding(top = 20.dp)) {
                    Section("Instructions") {
                        SectionCard {
                            Text(
                                skill.content,
                                color = NewTheme.TextPrimary,
                                fontSize = 12.5.sp,
                                fontFamily = ConsoleMonoFamily,
                                lineHeight = 20.sp,
                                modifier = Modifier.padding(18.dp),
                            )
                        }
                    }
                }
                Text(
                    "To change a skill, edit its file on any server. It reaches your other servers within a few minutes.",
                    color = NewTheme.TextSecondary,
                    fontSize = 13.sp,
                    modifier = Modifier.padding(start = 4.dp, top = 12.dp),
                )
                ActionButton(
                    "Delete",
                    onDelete,
                    kind = ActionButtonKind.Danger,
                    surface = NewTheme.Raised,
                    modifier = Modifier.fillMaxWidth().padding(top = 24.dp),
                )
            }
            PageHeader(title = skill.name, blurred = true, onBack = onBack, modifier = Modifier.align(Alignment.TopCenter))
        }
    }
}

@Composable
private fun Fact(
    label: String,
    value: String,
) {
    Row(Modifier.fillMaxWidth().padding(horizontal = 18.dp, vertical = 14.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(label, color = NewTheme.TextSecondary, fontSize = 14.sp, modifier = Modifier.weight(1f))
        Text(value, color = NewTheme.TextPrimary, fontSize = 14.sp, fontWeight = FontWeight.Medium)
    }
}

package com.console.mobile.feature.settings

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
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
import com.console.mobile.data.account.AccountPrompt
import com.console.mobile.data.account.AccountPrompts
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
import com.console.mobile.ui.theme.NewTheme
import dev.chrisbanes.haze.hazeSource
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.ChevronRight
import kotlinx.coroutines.launch

/** What the account copies to every server: global prompts and personal skills. */
@Composable
fun SyncPage(
    /** Null when they could not be loaded. */
    prompts: AccountPrompts?,
    skills: AccountSkills,
    /** The first load has not finished. */
    loading: Boolean,
    refreshing: Boolean,
    onRefresh: () -> Unit,
    onBack: () -> Unit,
    onOpenPrompts: () -> Unit,
    onChanged: () -> Unit,
) {
    var openPromptKey by remember { mutableStateOf<String?>(null) }
    var openKey by remember { mutableStateOf<String?>(null) }
    var error by remember { mutableStateOf<String?>(null) }
    val promptList = prompts?.prompts.orEmpty()
    val promptServers = prompts?.serversTotal ?: 0
    val openPrompt = promptList.firstOrNull { it.key == openPromptKey }
    val open = skills.skills.firstOrNull { it.key == openKey }

    fun delete(key: String) {
        AppContainer.actionScope.launch {
            runCatching { AppContainer.accountRepository.deleteSkill(key) }.onFailure { error = it.message }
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
                        "Kept on your account and copied to every server. Project prompts and skills stay with their project.",
                        color = NewTheme.TextSecondary,
                        fontSize = 13.sp,
                        modifier = Modifier.padding(horizontal = 4.dp, vertical = 8.dp),
                    )
                    error?.let { Text(it, color = NewTheme.Danger, fontSize = 13.sp, modifier = Modifier.padding(start = 4.dp, bottom = 8.dp)) }
                    Section("Prompts") {
                        if (promptList.isEmpty()) {
                            EmptyLine(
                                when {
                                    prompts != null -> "No global prompts yet. Add one on the Prompts page."
                                    loading || refreshing -> "Loading…"
                                    else -> "Your prompts could not be loaded."
                                },
                            )
                        }
                        promptList.forEachIndexed { i, p ->
                            if (i > 0) SectionDivider()
                            SyncRow(p.name, p.content, p.serversSynced, promptServers) { openPromptKey = p.key }
                        }
                    }
                    Section("Skills") {
                        if (skills.skills.isEmpty()) EmptyLine("No skills yet. Add one to ~/.agents/skills on any server.")
                        skills.skills.forEachIndexed { i, s ->
                            if (i > 0) SectionDivider()
                            SyncRow(s.name, s.description, s.serversSynced, skills.serversTotal) { openKey = s.key }
                        }
                    }
                }
            }
            PageHeader(title = "Sync", blurred = true, onBack = onBack, modifier = Modifier.align(Alignment.TopCenter))
        }
    }

    openPrompt?.let { prompt ->
        PromptSheet(
            prompt = prompt,
            total = promptServers,
            onDismiss = { openPromptKey = null },
            onOpenPrompts = onOpenPrompts,
        )
    }

    open?.let { skill ->
        SkillSheet(
            skill = skill,
            total = skills.serversTotal,
            onDismiss = { openKey = null },
            onDelete = {
                confirmAlert(
                    "Delete ${skill.name}?",
                    "It is removed from your account and from the copies on your servers. This can't be undone.",
                    listOf(
                        ConfirmButton("Cancel", cancel = true),
                        ConfirmButton("Delete", destructive = true) { delete(skill.key) },
                    ),
                )
            },
        )
    }

    skills.import?.let { import ->
        BaseSheet(onDismiss = ::dismissImport, title = "Found skills on your servers") {
            Text(
                "${(import.added + import.conflicts.map { it.name }).toSet().size} skills were already on your servers. They are now on your account and copied to every server.",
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
private fun EmptyLine(text: String) {
    Text(text, color = NewTheme.TextSecondary, fontSize = 14.sp, modifier = Modifier.padding(18.dp))
}

@Composable
private fun SyncRow(
    name: String,
    line: String,
    synced: Int,
    total: Int,
    onClick: () -> Unit,
) {
    Row(
        Modifier.fillMaxWidth().clickable(onClick = onClick).padding(horizontal = 18.dp, vertical = 14.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text(name, color = NewTheme.TextPrimary, fontSize = 16.sp, fontWeight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis)
            val behind = synced < total
            Text(
                if (behind) "On $synced of $total servers" else line.trim(),
                color = if (behind) NewTheme.Warning else NewTheme.TextSecondary,
                fontSize = 13.sp,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.padding(top = 2.dp),
            )
        }
        Icon(TablerIcons.Outline.ChevronRight, contentDescription = null, tint = NewTheme.TextMuted, modifier = Modifier.size(20.dp))
    }
}

@Composable
private fun PromptSheet(
    prompt: AccountPrompt,
    total: Int,
    onDismiss: () -> Unit,
    onOpenPrompts: () -> Unit,
) {
    BaseSheet(onDismiss = onDismiss, title = prompt.name) {
        // Its own scroll, so a long prompt does not push the button far down the sheet.
        Text(
            prompt.content,
            color = NewTheme.TextSecondary,
            fontSize = 14.sp,
            modifier = Modifier.padding(start = 4.dp, end = 4.dp, bottom = 14.dp).heightIn(max = 260.dp).verticalScroll(rememberScrollState()),
        )
        SectionCard {
            Fact("Last changed", lastChanged(prompt.updatedAt, prompt.updatedBy))
            SectionDivider()
            Fact("Servers", "${prompt.serversSynced} of $total")
        }
        Text(
            "Edits and deletes on the Prompts page reach every server.",
            color = NewTheme.TextSecondary,
            fontSize = 13.sp,
            modifier = Modifier.padding(start = 4.dp, top = 12.dp),
        )
        ActionButton(
            "Open in Prompts",
            onOpenPrompts,
            kind = ActionButtonKind.Primary,
            modifier = Modifier.fillMaxWidth().padding(top = 20.dp),
        )
    }
}

private fun lastChanged(
    at: Long,
    by: String,
) = formatTimeAgo(at) + if (by.isNotBlank()) " · $by" else ""

@Composable
private fun SkillSheet(
    skill: AccountSkill,
    total: Int,
    onDismiss: () -> Unit,
    onDelete: () -> Unit,
) {
    BaseSheet(onDismiss = onDismiss, title = skill.name) {
        if (skill.description.isNotBlank()) {
            Text(skill.description, color = NewTheme.TextSecondary, fontSize = 14.sp, modifier = Modifier.padding(bottom = 14.dp))
        }
        SectionCard {
            Fact("Version", skill.version.toString())
            SectionDivider()
            Fact("Last changed", lastChanged(skill.updatedAt, skill.updatedBy))
            SectionDivider()
            Fact("Servers", "${skill.serversSynced} of $total")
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
            modifier = Modifier.fillMaxWidth().padding(top = 20.dp),
        )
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

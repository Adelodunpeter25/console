package com.console.mobile.feature.pilot

import console.v1.ProjectInfo
import console.v1.SessionListItem

/** A session below a pilot, [depth] levels down (1 is one the pilot started). */
internal data class PilotNode(
    val session: SessionListItem,
    val depth: Int,
)

/** One pilot with everything below it, and how that stands. */
internal data class PilotCard(
    val pilot: SessionListItem,
    /** The server it is on, shown when there is more than one. */
    val serverName: String?,
    val below: List<PilotNode>,
    val working: Int,
    val needsYou: Int,
)

/** Pilots that belong together: all projects first, then one section per project. */
internal data class PilotSection(
    val key: String,
    val title: String,
    val pilots: List<PilotCard>,
)

internal const val ALL_PROJECTS_KEY = "all-projects"

/** The Chats list without pilots and the sessions below them, whatever a server's Pilot switch says: those belong to the Pilot page. */
fun withoutPilotFamilies(sessions: List<SessionListItem>): List<SessionListItem> {
    if (sessions.none { it.pilot }) return sessions
    val hidden = HashSet<String>()
    sessions.filter { it.pilot }.forEach { hidden += it.id }
    var grew = true
    while (grew) {
        grew = false
        for (s in sessions) {
            val parent = s.parent_session_id
            if (parent != null && parent in hidden && hidden.add(s.id)) grew = true
        }
    }
    return sessions.filter { it.id !in hidden }
}

/**
 * Pilots grouped for the Pilot page. A pilot with several projects belongs to no
 * one project, so it goes in "All projects". The server sends whole families, so
 * the sessions below each pilot are found from their parent links.
 */
internal fun buildPilotSections(
    sessions: List<SessionListItem>,
    projects: List<ProjectInfo>,
    isWorking: (SessionListItem) -> Boolean,
    needsYou: (SessionListItem) -> Boolean,
    serverNameOf: (SessionListItem) -> String? = { null },
): List<PilotSection> {
    val childrenOf = sessions.filter { it.parent_session_id != null }.groupBy { it.parent_session_id }
    fun below(id: String, depth: Int): List<PilotNode> =
        childrenOf[id].orEmpty().sortedBy { it.created_at }.flatMap { listOf(PilotNode(it, depth)) + below(it.id, depth + 1) }

    val cards =
        sessions.filter { it.pilot }.map { pilot ->
            val nodes = below(pilot.id, 1)
            PilotCard(
                pilot = pilot,
                serverName = serverNameOf(pilot),
                below = nodes,
                working = nodes.count { isWorking(it.session) },
                needsYou = nodes.count { needsYou(it.session) } + if (needsYou(pilot)) 1 else 0,
            )
        }
    val sorted = cards.sortedByDescending { it.pilot.updated_at }
    val sections = mutableListOf<PilotSection>()
    val everywhere = sorted.filter { it.pilot.pilot_project_ids.size > 1 }
    if (everywhere.isNotEmpty()) sections += PilotSection(ALL_PROJECTS_KEY, "All projects", everywhere)
    val perProject = sorted.filter { it.pilot.pilot_project_ids.size <= 1 }.groupBy { it.pilot.project_id }
    for (project in projects) {
        perProject[project.id]?.let { sections += PilotSection(project.id, project.name, it) }
    }
    return sections
}

/** Narrows the cards to the chosen projects; [ALL_PROJECTS_KEY] stands for pilots that work in several. Empty keeps them all. */
internal fun pilotMatches(
    pilot: SessionListItem,
    filter: Set<String>,
): Boolean {
    if (filter.isEmpty()) return true
    val key = if (pilot.pilot_project_ids.size > 1) ALL_PROJECTS_KEY else pilot.project_id
    return key != null && key in filter
}

/** "3 working · 1 needs you", or how it ended up. */
internal fun pilotSummary(card: PilotCard): String {
    if (card.below.isEmpty()) return "No sessions yet"
    val parts = mutableListOf<String>()
    if (card.working > 0) parts += "${card.working} working"
    if (card.needsYou > 0) parts += "${card.needsYou} needs you"
    if (parts.isEmpty()) {
        val n = card.below.size
        return if (n == 1) "1 session · all done" else "$n sessions · all done"
    }
    return parts.joinToString(" · ")
}

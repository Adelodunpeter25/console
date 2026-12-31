package com.console.mobile.ui.navigation

import kotlinx.serialization.Serializable

/**
 * Typed destinations — mirrors apps/mobile/components/layout/main-content.tsx MobileTab
 * plus onboarding. Navigation Compose 2.8 + kotlinx.serialization.
 */
@Serializable object RouteHome

@Serializable object RouteChat

@Serializable object RouteTerminal

@Serializable object RouteFiles

@Serializable object RouteDevices

@Serializable object RouteComputer

@Serializable data class RouteAgentBrowser(
    val sessionId: String,
)

@Serializable object RoutePorts

@Serializable object RoutePilot

@Serializable object RoutePullRequests

@Serializable data class RoutePullRequest(
    val serverId: String,
    val owner: String,
    val repo: String,
    val number: Int,
)

@Serializable data class RoutePullRequestFiles(
    val serverId: String,
    val owner: String,
    val repo: String,
    val number: Int,
)

@Serializable object RouteChanges

@Serializable data class RouteHtmlPreview(
    val path: String,
    val title: String = "",
)

@Serializable object RouteUsage

@Serializable object RouteSettings

// Settings, opened straight on Providers — where the GitHub token row lives.
// The project pickers' "Connect GitHub…" hands off here.
@Serializable object RouteSettingsProviders

@Serializable data class RouteNewProject(
    val serverId: String? = null,
)

/** [serverId] is the server the folder is added to; null falls back to the first saved server. */
@Serializable data class RouteAddProject(
    val serverId: String? = null,
)

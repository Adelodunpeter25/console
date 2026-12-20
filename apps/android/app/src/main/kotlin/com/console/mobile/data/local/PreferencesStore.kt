package com.console.mobile.data.local

import android.content.Context
import android.content.SharedPreferences
import com.console.mobile.core.util.ScrollMemory
import com.console.mobile.data.api.ConsoleJson
import com.console.mobile.data.store.Environment
import kotlinx.serialization.Serializable

@Serializable
data class PersistedEnvironments(
    val environments: List<Environment> = emptyList(),
)

class PreferencesStore(
    context: Context,
) {
    private val prefs: SharedPreferences =
        context.getSharedPreferences("console_prefs", Context.MODE_PRIVATE)
    private val scrollPrefs: SharedPreferences =
        context.getSharedPreferences("console_transcript_scroll", Context.MODE_PRIVATE)

    /**
     * The saved servers. Data saved by older versions may still carry an active
     * server id and a backend URL; both are ignored on read (unknown keys are
     * skipped) and never written back.
     */
    fun loadEnvironments(): List<Environment> {
        val raw = prefs.getString(KEY_ENVIRONMENTS, null) ?: return emptyList()
        return try {
            ConsoleJson.decodeFromString(PersistedEnvironments.serializer(), raw).environments
        } catch (_: Exception) {
            emptyList()
        }
    }

    fun saveEnvironments(environments: List<Environment>) {
        prefs.edit().remove(KEY_BACKEND_URL).apply()
        val payload = PersistedEnvironments(environments = environments)
        val json = ConsoleJson.encodeToString(PersistedEnvironments.serializer(), payload)
        prefs.edit().putString(KEY_ENVIRONMENTS, json).apply()
    }

    /**
     * Servers paired before accounts existed are dropped once. Returns true on
     * the launch that dropped them, so the caller can clear their credentials too.
     */
    fun clearPairedServersOnce(): Boolean {
        if (prefs.getBoolean(KEY_ACCOUNT_MIGRATED, false)) return false
        prefs.edit().remove(KEY_ENVIRONMENTS).remove(KEY_BACKEND_URL).putBoolean(KEY_ACCOUNT_MIGRATED, true).apply()
        return true
    }

    fun clearAll() {
        prefs.edit().clear().apply()
        scrollPrefs.edit().clear().apply()
    }

    /**
     * Environment ids whose setup panel was already dismissed.
     *
     * One bit per server, keyed by environment id — the same ids
     * [PersistedEnvironments] uses. Empty means every server still shows the
     * panel, which is what makes a fresh install and an upgraded one behave the
     * same (nothing stored reads as "nothing dismissed").
     *
     * Deliberately holds no setup state. Whether a server has a project or a
     * provider key is read live; storing it here would let the two disagree the
     * moment a user deleted their last project.
     */
    fun loadOnboardingDismissed(): Set<String> = prefs.getStringSet(KEY_ONBOARDING_DISMISSED, emptySet())?.toSet() ?: emptySet()

    /**
     * Whether the setup panel has been dismissed, for good.
     *
     * The panel is a first-run screen, not a per-server checklist: once it has
     * been skipped it does not come back, not on this server and not on one
     * added later. It used to be keyed by environment id, and the panel came
     * back anyway — pairing a server creates a *new* environment with a new
     * id, and the bit recorded for the old one did not apply to it.
     */
    fun isOnboardingDismissed(): Boolean = prefs.getBoolean(KEY_ONBOARDING_SEEN, false) || loadOnboardingDismissed().isNotEmpty()

    /** Dismiss the setup panel for good. */
    fun dismissOnboardingForever() {
        prefs.edit().putBoolean(KEY_ONBOARDING_SEEN, true).apply()
    }

    /**
     * The server the Settings pages last showed. It is only a starting point for
     * those pages: it is not where chats go, and it gates nothing. A saved id
     * that names a server which is no longer saved is ignored by the picker.
     */
    var settingsServerId: String?
        get() = prefs.getString(KEY_SETTINGS_SERVER, null)
        set(value) {
            if (value != null) {
                prefs.edit().putString(KEY_SETTINGS_SERVER, value).apply()
            } else {
                prefs.edit().remove(KEY_SETTINGS_SERVER).apply()
            }
        }

    /** The server the pull requests list was last shown for. Validated against the saved servers on read. */
    var pullRequestsServerId: String?
        get() = prefs.getString(KEY_PULL_REQUESTS_SERVER, null)
        set(value) {
            if (value != null) {
                prefs.edit().putString(KEY_PULL_REQUESTS_SERVER, value).apply()
            } else {
                prefs.edit().remove(KEY_PULL_REQUESTS_SERVER).apply()
            }
        }

    /** The pull request list filters as one JSON document; a new filter is a new field, not a new key. */
    var pullRequestFiltersJson: String?
        get() = prefs.getString(KEY_PULL_REQUEST_FILTERS, null)
        set(value) {
            if (value != null) {
                prefs.edit().putString(KEY_PULL_REQUEST_FILTERS, value).apply()
            } else {
                prefs.edit().remove(KEY_PULL_REQUEST_FILTERS).apply()
            }
        }

    /** The project of the last chat launched here; seeds the next new chat. */
    var lastChatProjectId: String?
        get() = prefs.getString(KEY_LAST_CHAT_PROJECT, null)
        set(value) {
            if (value != null) {
                prefs.edit().putString(KEY_LAST_CHAT_PROJECT, value).apply()
            } else {
                prefs.edit().remove(KEY_LAST_CHAT_PROJECT).apply()
            }
        }

    /** The environment (server) the home list was last filtered to. null means all. Validated against the saved servers on read. */
    var homeEnvFilter: String?
        get() = prefs.getString(KEY_HOME_ENV_FILTER, null)
        set(value) {
            if (value != null) {
                prefs.edit().putString(KEY_HOME_ENV_FILTER, value).apply()
            } else {
                prefs.edit().remove(KEY_HOME_ENV_FILTER).apply()
            }
        }

    /** The projects the home list was last filtered to. Empty means all. Validated against the loaded projects on read. */
    var homeProjectFilters: Set<String>
        get() = prefs.getStringSet(KEY_HOME_PROJECT_FILTERS, emptySet())?.toSet() ?: emptySet()
        set(value) {
            prefs.edit().putStringSet(KEY_HOME_PROJECT_FILTERS, value).apply()
        }

    /** Home section keys the user collapsed. Settled is collapsed until the
     * user first toggles something. */
    fun loadCollapsedSections(): Set<String> = prefs.getStringSet(KEY_COLLAPSED_SECTIONS, null)?.toSet() ?: setOf("settled")

    fun saveCollapsedSections(sections: Set<String>) {
        prefs.edit().putStringSet(KEY_COLLAPSED_SECTIONS, sections).apply()
    }

    internal fun loadTranscriptScroll(sessionId: String): ScrollMemory.Position? {
        val raw = scrollPrefs.getString(sessionId, null) ?: return null
        val parts = raw.split(':', limit = 4)
        if (parts.size != 4 || parts[0] != "v2") return null
        val offset = parts[1].toIntOrNull() ?: return null
        val atEnd = parts[2].toBooleanStrictOrNull() ?: return null
        return ScrollMemory.Position(index = 0, offset = offset, atEnd = atEnd, anchorKey = parts[3].ifEmpty { null })
    }

    internal fun saveTranscriptScroll(
        sessionId: String,
        position: ScrollMemory.Position,
    ) {
        scrollPrefs
            .edit()
            .putString(sessionId, "v2:${position.offset}:${position.atEnd}:${position.anchorKey.orEmpty()}")
            .apply()
    }

    companion object {
        const val KEY_BACKEND_URL = "backend_url"
        const val KEY_ENVIRONMENTS = "environments_data"
        const val KEY_ONBOARDING_DISMISSED = "onboarding_dismissed"
        const val KEY_ONBOARDING_SEEN = "onboarding_seen"
        const val KEY_ACCOUNT_MIGRATED = "account_migrated"
        const val KEY_COLLAPSED_SECTIONS = "home_collapsed_sections"
        const val KEY_SETTINGS_SERVER = "settings_server_id"
        const val KEY_PULL_REQUESTS_SERVER = "pull_requests_server_id"
        const val KEY_PULL_REQUEST_FILTERS = "pull_request_filters"
        const val KEY_LAST_CHAT_PROJECT = "last_chat_project_id"
        const val KEY_HOME_ENV_FILTER = "home_env_filter"
        const val KEY_HOME_PROJECT_FILTERS = "home_project_filters"
    }
}

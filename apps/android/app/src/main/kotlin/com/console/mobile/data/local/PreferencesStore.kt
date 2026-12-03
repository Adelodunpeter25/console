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
    val activeId: String? = null,
)

class PreferencesStore(context: Context) {
    private val prefs: SharedPreferences =
        context.getSharedPreferences("console_prefs", Context.MODE_PRIVATE)
    private val scrollPrefs: SharedPreferences =
        context.getSharedPreferences("console_transcript_scroll", Context.MODE_PRIVATE)

    var backendUrl: String?
        get() = prefs.getString(KEY_BACKEND_URL, null)
        set(value) {
            if (value != null) prefs.edit().putString(KEY_BACKEND_URL, value).apply()
            else prefs.edit().remove(KEY_BACKEND_URL).apply()
        }

    fun loadEnvironments(): Pair<List<Environment>, String?> {
        val raw = prefs.getString(KEY_ENVIRONMENTS, null)
        if (raw != null) {
            try {
                val parsed = ConsoleJson.decodeFromString(PersistedEnvironments.serializer(), raw)
                val envs = parsed.environments
                val activeId = if (parsed.activeId != null && envs.any { it.id == parsed.activeId }) parsed.activeId else null
                return envs to activeId
            } catch (_: Exception) {
            }
        }
        return emptyList<Environment>() to null
    }

    fun saveEnvironments(environments: List<Environment>, activeId: String?) {
        val activeUrl = environments.firstOrNull { it.id == activeId }?.url
        backendUrl = activeUrl
        val payload = PersistedEnvironments(environments = environments, activeId = activeId)
        val json = ConsoleJson.encodeToString(PersistedEnvironments.serializer(), payload)
        prefs.edit().putString(KEY_ENVIRONMENTS, json).apply()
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
    fun loadOnboardingDismissed(): Set<String> =
        prefs.getStringSet(KEY_ONBOARDING_DISMISSED, emptySet())?.toSet() ?: emptySet()

    /**
     * Whether the setup panel has been dismissed, for good.
     *
     * The panel is a first-run screen, not a per-server checklist: once it has
     * been skipped it does not come back, not on this server and not on one
     * added later. It used to be keyed by environment id, and the panel came
     * back anyway — pairing a server creates a *new* environment with a new
     * id, and the bit recorded for the old one did not apply to it.
     */
    fun isOnboardingDismissed(): Boolean =
        prefs.getBoolean(KEY_ONBOARDING_SEEN, false) || loadOnboardingDismissed().isNotEmpty()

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
            if (value != null) prefs.edit().putString(KEY_SETTINGS_SERVER, value).apply()
            else prefs.edit().remove(KEY_SETTINGS_SERVER).apply()
        }

    /** Home section keys the user collapsed. Settled is collapsed until the
     * user first toggles something. */
    fun loadCollapsedSections(): Set<String> =
        prefs.getStringSet(KEY_COLLAPSED_SECTIONS, null)?.toSet() ?: setOf("settled")

    fun saveCollapsedSections(sections: Set<String>) {
        prefs.edit().putStringSet(KEY_COLLAPSED_SECTIONS, sections).apply()
    }

    internal fun loadTranscriptScroll(sessionId: String): ScrollMemory.Position? {
        val raw = scrollPrefs.getString(sessionId, null) ?: return null
        val parts = raw.split(':')
        if (parts.size != 3) return null
        val index = parts[0].toIntOrNull() ?: return null
        val offset = parts[1].toIntOrNull() ?: return null
        val atEnd = parts[2].toBooleanStrictOrNull() ?: return null
        return ScrollMemory.Position(index = index, offset = offset, atEnd = atEnd)
    }

    internal fun saveTranscriptScroll(sessionId: String, position: ScrollMemory.Position) {
        scrollPrefs.edit()
            .putString(sessionId, "${position.index}:${position.offset}:${position.atEnd}")
            .apply()
    }

    companion object {
        const val KEY_BACKEND_URL = "backend_url"
        const val KEY_ENVIRONMENTS = "environments_data"
        const val KEY_ONBOARDING_DISMISSED = "onboarding_dismissed"
        const val KEY_ONBOARDING_SEEN = "onboarding_seen"
        const val KEY_COLLAPSED_SECTIONS = "home_collapsed_sections"
        const val KEY_SETTINGS_SERVER = "settings_server_id"
    }
}

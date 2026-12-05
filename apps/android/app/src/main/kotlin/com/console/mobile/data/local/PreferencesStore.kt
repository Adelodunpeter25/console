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

/**
 * The floating ("new chat") draft as last pushed locally: text plus the
 * composer's picks and when they were pushed. The server's synced draft is
 * authoritative; this only covers the gap before its response lands (or while
 * the server is unreachable).
 */
@Serializable
data class PersistedFloatingDraft(
    val text: String = "",
    val projectId: String = "",
    val branchMode: String = "",
    val branchName: String = "",
    val worktreeBase: String = "",
    val provider: String = "",
    val modelId: String = "",
    val thinkingLevel: String = "",
    val approvalMode: String = "",
    val serverId: String = "",
    val updatedAt: Long = 0,
)

class PreferencesStore(context: Context) {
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
     * The last locally pushed floating draft. Not the synced draft's cache —
     * the server copy wins whenever it arrives and is newer — only the offline
     * fallback so a process death or a failed pull does not empty the composer.
     */
    fun loadFloatingDraft(): PersistedFloatingDraft? {
        val raw = prefs.getString(KEY_FLOATING_DRAFT, null) ?: return null
        return try {
            ConsoleJson.decodeFromString(PersistedFloatingDraft.serializer(), raw)
        } catch (_: Exception) {
            null
        }
    }

    fun saveFloatingDraft(draft: PersistedFloatingDraft) {
        prefs.edit()
            .putString(KEY_FLOATING_DRAFT, ConsoleJson.encodeToString(PersistedFloatingDraft.serializer(), draft))
            .apply()
    }

    fun clearFloatingDraft() {
        prefs.edit().remove(KEY_FLOATING_DRAFT).apply()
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
        const val KEY_FLOATING_DRAFT = "floating_draft"
    }
}

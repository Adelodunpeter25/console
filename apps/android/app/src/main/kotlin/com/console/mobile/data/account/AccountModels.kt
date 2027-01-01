package com.console.mobile.data.account

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

@Serializable
data class AccountProfile(
    val id: String,
    val email: String,
    @SerialName("display_name") val displayName: String,
)

/** A server on the account, with the addresses a client can reach it at. */
@Serializable
data class AccountServer(
    val id: String,
    val name: String,
    val platform: String = "",
    val version: String = "",
    @SerialName("base_url") val baseUrl: String = "",
    @SerialName("iroh_url") val irohUrl: String = "",
    @SerialName("relay_url") val relayUrl: String = "",
    @SerialName("last_heartbeat_at") val lastHeartbeatAt: Long? = null,
) {
    /** Addresses to try in order: iroh first, the relay as the fallback. */
    val addresses: List<String> get() = listOf(irohUrl, relayUrl).filter { it.isNotBlank() }
}

/** Startup view of a server: the id token minting matches on, plus its addresses. */
@Serializable
data class ServerAddress(
    val id: String,
    @SerialName("base_url") val baseUrl: String = "",
    @SerialName("iroh_url") val irohUrl: String = "",
    @SerialName("relay_url") val relayUrl: String = "",
) {
    val addresses: List<String> get() = listOf(irohUrl, relayUrl).filter { it.isNotBlank() }
}

/** One signed-in device on the account. */
@Serializable
data class AccountDevice(
    val id: String,
    val name: String = "",
    val platform: String = "",
    @SerialName("user_agent") val userAgent: String = "",
    @SerialName("created_at") val createdAt: Long = 0,
    @SerialName("last_used_at") val lastUsedAt: Long = 0,
    @SerialName("expires_at") val expiresAt: Long = 0,
    val current: Boolean = false,
)

/** One personal skill on the account. */
@Serializable
data class AccountSkill(
    val key: String,
    val name: String = "",
    val description: String = "",
    val content: String = "",
    val version: Long = 0,
    @SerialName("updated_at") val updatedAt: Long = 0,
    @SerialName("updated_by") val updatedBy: String = "",
    /** How many of the account's servers have this version. */
    @SerialName("servers_synced") val serversSynced: Int = 0,
)

@Serializable
data class SkillConflict(
    val name: String,
    val from: String = "",
)

/** What a server found on its own disk when it first joined the account. */
@Serializable
data class SkillImport(
    val added: List<String> = emptyList(),
    val conflicts: List<SkillConflict> = emptyList(),
)

@Serializable
data class AccountSkills(
    val skills: List<AccountSkill> = emptyList(),
    @SerialName("servers_total") val serversTotal: Int = 0,
    val import: SkillImport? = null,
)

/** One global prompt on the account. */
@Serializable
data class AccountPrompt(
    val key: String,
    val name: String = "",
    val content: String = "",
    @SerialName("updated_at") val updatedAt: Long = 0,
    @SerialName("updated_by") val updatedBy: String = "",
    /** How many of the account's servers have this version. */
    @SerialName("servers_synced") val serversSynced: Int = 0,
)

@Serializable
data class AccountPrompts(
    val prompts: List<AccountPrompt> = emptyList(),
    @SerialName("servers_total") val serversTotal: Int = 0,
)

/** A machine waiting for this account to approve it. */
@Serializable
data class PendingEnrollment(
    val id: String,
    @SerialName("machine_name") val machineName: String,
    val platform: String = "",
    val ip: String = "",
    @SerialName("check_code") val checkCode: String,
    @SerialName("expires_at") val expiresAt: Long,
)

@Serializable
data class EnrollCode(
    val code: String,
    @SerialName("expires_at") val expiresAt: Long,
)

/** The stored sign-in: the session token and who it belongs to. */
@Serializable
data class AccountSession(
    val token: String,
    @SerialName("device_id") val deviceId: String = "",
    val expiresAt: Long,
    val profile: AccountProfile,
)

/** A control plane error with its stable code, e.g. "invalid_credentials". */
class AccountException(
    message: String,
    val code: String,
    val status: Int,
) : Exception(message) {
    val isUnauthorized: Boolean get() = status == 401 && code == "unauthorized"
}

@Serializable internal data class AccountEnvelope(
    val account: AccountProfile,
)

@Serializable
internal data class LoginReply(
    val token: String,
    @SerialName("device_id") val deviceId: String = "",
    @SerialName("expires_at") val expiresAt: Long,
    val account: AccountProfile,
)

@Serializable internal data class ServersReply(
    val servers: List<AccountServer> = emptyList(),
)

@Serializable data class ServerAddressesReply(
    val servers: List<ServerAddress> = emptyList(),
)

@Serializable internal data class DevicesReply(
    val devices: List<AccountDevice> = emptyList(),
)

@Serializable data class AccountOverviewReply(
    val servers: List<AccountServer> = emptyList(),
    val devices: List<AccountDevice> = emptyList(),
    val enrollments: List<PendingEnrollment> = emptyList(),
    val skills: AccountSkills = AccountSkills(),
    val prompts: AccountPrompts? = null,
)

@Serializable internal data class EnrollmentsReply(
    val enrollments: List<PendingEnrollment> = emptyList(),
)

@Serializable
internal data class TokenReply(
    val token: String,
    @SerialName("expires_at") val expiresAt: Long,
)

@Serializable
internal data class ErrorReply(
    val error: ErrorBody? = null,
) {
    @Serializable data class ErrorBody(
        val code: String = "",
        val message: String = "",
    )
}

package com.console.mobile.data.account

import com.console.mobile.data.api.ConsoleJson
import kotlinx.serialization.KSerializer
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import java.io.IOException

/**
 * The Console account service. The app talks to it directly, so a fresh
 * install can sign in before it knows any server. Calls block: run them off the
 * main thread.
 */
class AccountApi(
    private val client: OkHttpClient,
    private val baseUrl: () -> String = { HarnessControlPlane.url ?: DEFAULT_URL },
) {
    private val jsonMedia = "application/json; charset=utf-8".toMediaType()

    private fun <T> call(
        method: String,
        path: String,
        serializer: KSerializer<T>?,
        token: String? = null,
        body: String? = null,
    ): T? {
        val builder = Request.Builder().url(baseUrl().trimEnd('/') + path)
        if (token != null) builder.header("Authorization", "Bearer $token")
        val payload = if (method == "GET") null else (body ?: "{}").toRequestBody(jsonMedia)
        builder.method(method, payload)
        client.newCall(builder.build()).execute().use { res ->
            val text = res.body?.string().orEmpty()
            if (!res.isSuccessful) {
                val err = runCatching { ConsoleJson.decodeFromString(ErrorReply.serializer(), text).error }.getOrNull()
                throw AccountException(err?.message?.ifBlank { null } ?: "Request failed (${res.code})", err?.code.orEmpty(), res.code)
            }
            return serializer?.let { ConsoleJson.decodeFromString(it, text) }
        }
    }

    fun signUp(
        email: String,
        password: String,
        displayName: String,
    ): AccountProfile =
        call(
            "POST",
            "/v1/auth/signup",
            AccountEnvelope.serializer(),
            body =
                buildJsonObject {
                    put("email", email)
                    put("password", password)
                    put("display_name", displayName)
                }.toString(),
        )!!.account

    fun signIn(
        email: String,
        password: String,
        deviceName: String = "",
        platform: String = "",
        deviceId: String = "",
    ): AccountSession {
        val r =
            call(
                "POST",
                "/v1/auth/login",
                LoginReply.serializer(),
                body =
                    buildJsonObject {
                        put("email", email)
                        put("password", password)
                        if (deviceName.isNotBlank()) put("device_name", deviceName)
                        if (platform.isNotBlank()) put("platform", platform)
                        if (deviceId.isNotBlank()) put("device_id", deviceId)
                    }.toString(),
            )!!
        return AccountSession(token = r.token, deviceId = r.deviceId, expiresAt = r.expiresAt, profile = r.account)
    }

    fun devices(token: String): List<com.console.mobile.data.account.AccountDevice> = call("GET", "/v1/app/devices", DevicesReply.serializer(), token)!!.devices

    fun revokeDevice(
        token: String,
        deviceId: String,
    ) {
        call<Unit>("POST", "/v1/app/devices/" + java.net.URLEncoder.encode(deviceId, "UTF-8") + "/revoke", null, token)
    }

    fun renameDevice(
        token: String,
        deviceId: String,
        name: String,
    ) {
        val id = java.net.URLEncoder.encode(deviceId, "UTF-8")
        call<Unit>("POST", "/v1/app/devices/$id/rename", null, token, buildJsonObject { put("name", name) }.toString())
    }

    fun skills(token: String): com.console.mobile.data.account.AccountSkills =
        call("GET", "/v1/app/skills", com.console.mobile.data.account.AccountSkills.serializer(), token)!!

    fun prompts(token: String): AccountPrompts = call("GET", "/v1/app/prompts", AccountPrompts.serializer(), token)!!

    fun deleteSkill(
        token: String,
        key: String,
    ) {
        call<Unit>("POST", "/v1/app/skills/" + key + "/delete", null, token)
    }

    fun dismissSkillImport(token: String) {
        call<Unit>("POST", "/v1/app/skills/import/dismiss", null, token)
    }

    fun setPushToken(
        token: String,
        pushToken: String,
    ) {
        call<Unit>("POST", "/v1/app/push-token", null, token, buildJsonObject { put("token", pushToken) }.toString())
    }

    fun revokeOtherDevices(token: String) {
        call<Unit>("POST", "/v1/app/devices/revoke-others", null, token)
    }

    fun signOut(token: String) {
        call<Unit>("POST", "/v1/auth/logout", null, token)
    }

    fun me(token: String): AccountProfile = call("GET", "/v1/me", AccountEnvelope.serializer(), token)!!.account

    fun overview(token: String): AccountOverviewReply = call("GET", "/v1/app/overview", AccountOverviewReply.serializer(), token)!!

    fun servers(token: String): List<AccountServer> = call("GET", "/v1/app/servers", ServersReply.serializer(), token)!!.servers

    /** Startup only: id and addresses, so tokens can be minted at once. */
    fun serverAddresses(token: String): List<ServerAddress> = call("GET", "/v1/app/server-addresses", ServerAddressesReply.serializer(), token)!!.servers

    /** [serverAddresses] plus a server token for each; an older control plane leaves the tokens out. */
    fun serverAddressesWithTokens(token: String): List<ServerGrant> =
        call("GET", "/v1/app/server-addresses?tokens=1", ServerGrantsReply.serializer(), token)!!.servers

    fun renameServer(
        token: String,
        serverId: String,
        name: String,
    ) {
        call<Unit>("POST", "/v1/app/servers/$serverId/rename", null, token, buildJsonObject { put("name", name) }.toString())
    }

    fun revokeServer(
        token: String,
        serverId: String,
    ) {
        call<Unit>("POST", "/v1/app/servers/$serverId/revoke", null, token)
    }

    fun pendingEnrollments(token: String): List<PendingEnrollment> = call("GET", "/v1/app/enrollments", EnrollmentsReply.serializer(), token)!!.enrollments

    fun resolveEnrollment(
        token: String,
        id: String,
        approve: Boolean,
        name: String = "",
    ) {
        val body = if (approve && name.isNotBlank()) buildJsonObject { put("name", name) }.toString() else "{}"
        call<Unit>("POST", "/v1/app/enrollments/$id/${if (approve) "approve" else "reject"}", null, token, body)
    }

    fun createEnrollCode(token: String): EnrollCode = call("POST", "/v1/app/enroll-codes", EnrollCode.serializer(), token)!!

    /** A 15 minute token a server accepts as this account. */
    fun serverToken(
        token: String,
        serverId: String,
    ): Pair<String, Long> {
        val r =
            call(
                "POST",
                "/v1/app/token",
                TokenReply.serializer(),
                token,
                buildJsonObject { put("server_id", serverId) }.toString(),
            )!!
        return r.token to r.expiresAt
    }

    companion object {
        const val DEFAULT_URL = "https://control-plane.adelodunpeter.workers.dev"

        fun isNetworkFailure(e: Throwable) = e is IOException
    }
}

@kotlinx.serialization.Serializable
data class ServerGrant(
    val id: String,
    @kotlinx.serialization.SerialName("base_url") val baseUrl: String = "",
    @kotlinx.serialization.SerialName("iroh_url") val irohUrl: String = "",
    @kotlinx.serialization.SerialName("relay_url") val relayUrl: String = "",
    val token: String = "",
    @kotlinx.serialization.SerialName("token_expires_at") val tokenExpiresAt: Long = 0,
) {
    val address: ServerAddress get() = ServerAddress(id = id, baseUrl = baseUrl, irohUrl = irohUrl, relayUrl = relayUrl)
}

@kotlinx.serialization.Serializable
internal data class ServerGrantsReply(
    val servers: List<ServerGrant> = emptyList(),
)

/** Debug harness only: set from the launch intent to point sign-in at a preview control plane. */
object HarnessControlPlane {
    @Volatile var url: String? = null
}

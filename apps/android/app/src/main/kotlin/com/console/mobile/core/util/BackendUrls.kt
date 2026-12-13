package com.console.mobile.core.util

import com.console.mobile.SharedNative

/**
 * The URL requests to [serverUrl] are sent to: an iroh address becomes the
 * loopback port of its tunnel, anything else is returned unchanged. When the
 * tunnel cannot be made the address is returned as is, so the request fails
 * with a connection error instead of reaching the wrong server.
 */
fun reachableUrl(serverUrl: String): String =
    resolveReachableUrl(serverUrl, onFailure = null)

/**
 * As [reachableUrl], but calls [onFailure] with the node ID when an iroh
 * tunnel could not be built. The caller can then reset the cached tunnel so a
 * later request binds a fresh loopback port instead of reusing a dead one.
 */
fun resolveReachableUrl(
    serverUrl: String,
    onFailure: ((String) -> Unit)?,
): String {
    val nodeId = irohNodeId(serverUrl) ?: return serverUrl
    return SharedNative.irohTunnel(nodeId).also {
        if (it == null) onFailure?.invoke(nodeId)
    } ?: serverUrl
}

/** The node ID of a `console-iroh://<node-id>[/...]` address, or null. */
fun irohNodeId(url: String): String? = SharedNative.irohNodeId(url)

/** An http(s) or iroh URL for [input], or null when it is not a usable address. */
fun normalizeBackendUrl(input: String): String? = SharedNative.normalizeBackendUrl(input)

/**
 * "192.168.1.102:2003" — the host plus its port when the URL carries one, since
 * two servers on the same LAN are told apart by the port, not the host. Falls
 * back to the bare host, then to the raw string if the URL won't parse.
 */
fun urlHostPort(url: String): String =
    try {
        val uri = java.net.URI(url)
        val host = uri.host
        val port = uri.port
        when {
            host == null -> url
            port > 0 -> "$host:$port"
            else -> host
        }
    } catch (_: Exception) {
        url
    }

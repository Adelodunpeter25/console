package com.console.mobile.feature.ports

import console.v1.ForwardedPort

/**
 * One line of the ports list: a port the server forwards and its public
 * relay URL. The URL is blank until the server's relay has connected.
 */
data class PortRow(
    val port: Int,
    val projectId: String?,
    val url: String?,
) {
    val reachable: Boolean get() = url != null
}

/** The forwarded ports in the order they are shown: ascending port. */
fun portRows(ports: List<ForwardedPort>): List<PortRow> =
    ports.sortedBy { it.port }.map { port ->
        PortRow(
            port = port.port,
            projectId = port.project_id?.takeIf { it.isNotBlank() },
            url = port.url.takeIf { it.isNotBlank() },
        )
    }

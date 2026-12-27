package com.console.mobile.data.stream

import okhttp3.Request
import okhttp3.Response
import java.util.concurrent.TimeUnit

private const val PING_HEADER = "X-Ping-Seconds"
private const val WANTED_PING_SECONDS = 5L
private const val MISSED_PINGS = 3L

/** Ask the server to ping a live stream often, so a dead connection is noticed soon. */
fun Request.Builder.askForPings(): Request.Builder = header(PING_HEADER, WANTED_PING_SECONDS.toString())

/**
 * End the stream once three pings are missed. The server's reply says how often
 * it pings; an older one does not, and keeps the client's longer read timeout.
 */
fun Response.limitSilence() {
    val ping = header(PING_HEADER)?.toLongOrNull()?.takeIf { it > 0 } ?: return
    body?.source()?.timeout()?.timeout(ping * MISSED_PINGS, TimeUnit.SECONDS)
}

package com.console.mobile.core.notification

/** What to do to the running notification streams so they match the saved servers. */
data class StreamPlan(val start: Set<String>, val stop: Set<String>)

/**
 * Compares the servers that should have a stream (id to address) with the
 * ones that do. A server whose address changed is stopped and started again,
 * because its old stream is pointed at the old address.
 */
fun planStreams(desired: Map<String, String>, running: Map<String, String>): StreamPlan {
    val start = desired.filter { (id, url) -> running[id] != url }.keys
    val stop = running.filter { (id, url) -> desired[id] != url }.keys
    return StreamPlan(start = start, stop = stop)
}

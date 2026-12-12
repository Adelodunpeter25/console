package com.console.mobile

import com.squareup.moshi.Moshi
import com.squareup.wire.WireJsonAdapterFactory
import console.v1.BusEvent
import console.v1.BusReset
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

/**
 * Golden-fixture tests for the realtime bus envelope. Fixtures live in
 * proto/testdata/events and are shared by Go, Rust, and Kotlin.
 */
class EventsFixtureTest {
    private val moshi: Moshi =
        Moshi
            .Builder()
            .add(WireJsonAdapterFactory())
            .build()
    private val eventAdapter = moshi.adapter(BusEvent::class.java)
    private val resetAdapter = moshi.adapter(BusReset::class.java)

    private fun fixture(name: String): String = File("../../../proto/testdata/events/$name").readText().trim()

    @Test
    fun decodesGoldenEventFixture() {
        val msg = eventAdapter.fromJson(fixture("event.json"))!!
        // protojson writes int64 as a quoted string; Wire reads it as a Long.
        assertEquals(1042L, msg.seq)
        assertEquals(1754300000123L, msg.version)
        assertEquals("session", msg.entity)
        assertEquals("sess_abc", msg.id)
        assertEquals("updated", msg.op)
        assertEquals("proj_1", msg.project_id)
        assertEquals("dev_desktop", msg.origin)
        assertEquals("""{"title":"Fix login"}""", msg.data_)
    }

    @Test
    fun absentOptionalsStayNull() {
        val msg = eventAdapter.fromJson(fixture("event_created.json"))!!
        assertEquals(1043L, msg.seq)
        assertEquals("message", msg.entity)
        assertEquals("created", msg.op)
        assertNull(msg.project_id)
        assertNull(msg.origin)
        assertNull(msg.data_)
    }

    @Test
    fun decodesGoldenResetFixture() {
        val msg = resetAdapter.fromJson(fixture("reset.json"))!!
        assertEquals(77L, msg.seq)
    }

    @Test
    fun encodesCamelCase() {
        val raw =
            eventAdapter.toJson(
                BusEvent(
                    seq = 1L,
                    entity = "session",
                    id = "s1",
                    op = "created",
                    version = 2L,
                    project_id = "p1",
                ),
            )
        assertTrue(raw, raw.contains("\"projectId\":\"p1\""))
        assertTrue(raw, raw.contains("\"seq\":\"1\""))
    }
}

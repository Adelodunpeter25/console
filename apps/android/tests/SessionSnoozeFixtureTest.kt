package com.console.mobile

import com.squareup.moshi.Moshi
import com.squareup.wire.WireJsonAdapterFactory
import console.v1.SessionHeader
import console.v1.SessionSnoozeResponse
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

/** Snoozed chats: the wire fixtures. "unsnooze" stays decode-only —
 *  Wire drops default-valued `snoozed: false` on encode but reads it back. */
class SessionSnoozeFixtureTest {
    private val moshi = Moshi.Builder().add(WireJsonAdapterFactory()).build()

    private fun fixture(name: String): String = File("../../../proto/testdata/session/$name").readText().trim()

    @Test
    fun decodesGoldenSnoozedHeader() {
        val header = moshi.adapter(SessionHeader::class.java).fromJson(fixture("header_snoozed.json"))!!
        assertEquals(1700003600000L, header.snoozed_until)
        assertEquals("snoozed", header.row_status)
    }

    @Test
    fun decodesGoldenSnoozeAndUnsnoozeResponses() {
        val adapter = moshi.adapter(SessionSnoozeResponse::class.java)
        val snoozed = adapter.fromJson(fixture("snooze.json"))!!
        assertTrue(snoozed.snoozed)
        assertEquals(1700003600000L, snoozed.snoozed_until)
        val unsnoozed = adapter.fromJson(fixture("unsnooze.json"))!!
        assertEquals(false, unsnoozed.snoozed)
        assertNull(unsnoozed.snoozed_until)
    }
}

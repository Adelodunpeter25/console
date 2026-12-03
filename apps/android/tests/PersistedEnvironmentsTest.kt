package com.console.mobile

import com.console.mobile.data.api.ConsoleJson
import com.console.mobile.data.local.PersistedEnvironments
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Test

/** Servers saved by an older version still carry an active id; it is ignored, never written back. */
class PersistedEnvironmentsTest {
    private val old = """{"environments":[{"id":"a","name":"Home","url":"http://h:3000"},{"id":"b","name":"Work","url":"http://w:3000"}],"activeId":"b"}"""

    @Test
    fun anOldSaveWithAnActiveIdStillLoadsEveryServer() {
        val parsed = ConsoleJson.decodeFromString(PersistedEnvironments.serializer(), old)
        assertEquals(listOf("a", "b"), parsed.environments.map { it.id })
    }

    @Test
    fun theActiveIdIsNotWrittenBack() {
        val parsed = ConsoleJson.decodeFromString(PersistedEnvironments.serializer(), old)
        val out = ConsoleJson.encodeToString(PersistedEnvironments.serializer(), parsed)
        assertFalse(out.contains("activeId"))
    }

    @Test
    fun anEmptySaveLoadsNoServers() {
        val parsed = ConsoleJson.decodeFromString(PersistedEnvironments.serializer(), """{"environments":[]}""")
        assertEquals(0, parsed.environments.size)
    }
}

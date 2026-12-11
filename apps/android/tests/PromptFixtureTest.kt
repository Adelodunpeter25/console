package com.console.mobile

import com.squareup.moshi.Moshi
import com.squareup.moshi.Types
import com.squareup.wire.WireJsonAdapterFactory
import console.v1.Prompt
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

class PromptFixtureTest {
    private val moshi: Moshi =
        Moshi
            .Builder()
            .add(WireJsonAdapterFactory())
            .build()
    private val listAdapter =
        moshi.adapter<List<Prompt>>(
            Types.newParameterizedType(List::class.java, Prompt::class.java),
        )

    private fun fixture(name: String): String = File("../../../proto/testdata/prompts/$name").readText().trim()

    @Test
    fun decodesGoldenPromptList() {
        val prompts = listAdapter.fromJson(fixture("list.json"))!!
        assertEquals(3, prompts.size)
        assertEquals("prompt_1", prompts[0].id)
        assertEquals("Release notes", prompts[0].name)
        assertTrue(prompts[0].enabled)
        assertEquals(1_700_000_000_000L, prompts[0].created_at)

        // A discovered disabled prompt omits `enabled` and reads as false.
        assertEquals("prompt_2", prompts[1].id)
        assertEquals("Push branch", prompts[1].name)
        assertFalse(prompts[1].enabled)
        assertEquals(1_700_000_000_003L, prompts[1].updated_at)

        assertEquals("prompt_3", prompts[2].id)
        assertEquals("project_1", prompts[2].project_id)
        assertTrue(prompts[2].enabled)
    }

    @Test
    fun ignoresUnknownFields() {
        val prompt =
            moshi.adapter(Prompt::class.java).fromJson(
                """{"id":"p","name":"n","content":"c","enabled":true,"futureField":"x"}""",
            )!!
        assertEquals("n", prompt.name)
        assertTrue(prompt.enabled)
    }
}

package com.console.mobile

import com.console.mobile.data.model.toUi
import com.squareup.moshi.Moshi
import com.squareup.wire.WireJsonAdapterFactory
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File
import console.v1.AgentMessage as WireMessage
import console.v1.ToolCall as WireToolCall

/**
 * Golden-fixture tests for the messages migration. Fixtures live in
 * proto/testdata/message and are shared by Go, Rust, and Kotlin.
 */
class MessagesFixtureTest {
    private val moshi: Moshi =
        Moshi
            .Builder()
            .add(WireJsonAdapterFactory())
            .build()
    private val messageAdapter = moshi.adapter(WireMessage::class.java)

    private fun fixture(name: String): String = File("../../../proto/testdata/message/$name").readText().trim()

    @Test
    fun decodesGoldenUserFixture() {
        val ui = messageAdapter.fromJson(fixture("user.json"))!!.toUi()!!
        check(ui is com.console.mobile.data.model.UserMessage)
        assertEquals("Hello", ui.content)
        assertEquals(1, ui.attachments?.size)
        assertEquals(listOf("/a.ts"), ui.contextFiles)
    }

    @Test
    fun userMessageCarriesItsApprovalMode() {
        val ui =
            messageAdapter
                .fromJson(
                    "{\"user\":{\"content\":\"plan it\",\"approvalMode\":\"plan-mode\"}}",
                )!!
                .toUi()!!
        check(ui is com.console.mobile.data.model.UserMessage)
        assertEquals("plan-mode", ui.approvalMode)
        // Stored before the server recorded the mode: unknown, not plan.
        val old = messageAdapter.fromJson(fixture("user.json"))!!.toUi()!!
        check(old is com.console.mobile.data.model.UserMessage)
        assertEquals(null, old.approvalMode)
    }

    @Test
    fun decodesGoldenAssistantFixture() {
        val ui = messageAdapter.fromJson(fixture("assistant.json"))!!.toUi()!!
        check(ui is com.console.mobile.data.model.AssistantMessage)
        assertEquals(3, ui.content.size)
        val call = (ui.content[2] as com.console.mobile.data.model.ToolCallPart).call
        assertEquals("c1", call.id)
        assertEquals(
            "/a",
            call.arguments
                ?.jsonObject
                ?.get("path")
                ?.jsonPrimitive
                ?.content,
        )
    }

    @Test
    fun decodesGoldenToolResultFixture() {
        val ui = messageAdapter.fromJson(fixture("toolresult.json"))!!.toUi()!!
        check(ui is com.console.mobile.data.model.ToolResultMessage)
        assertEquals("c1", ui.results[0].toolCallId)
        assertEquals(
            true,
            ui.results[0]
                .content
                ?.jsonObject
                ?.get("ok")
                ?.jsonPrimitive
                ?.boolean,
        )
    }

    @Test
    fun decodesGoldenMcpAppToolResultFixture() {
        val ui = messageAdapter.fromJson(fixture("toolresult_mcp_app.json"))!!.toUi()!!
        check(ui is com.console.mobile.data.model.ToolResultMessage)
        val app = ui.results[0].mcpApp!!
        assertEquals("weather", app.serverId)
        assertEquals("get_forecast", app.tool)
        assertEquals("ui://weather/forecast", app.resourceUri)
        assertEquals(
            "Lagos",
            app.toolInput
                ?.jsonObject
                ?.get("city")
                ?.jsonPrimitive
                ?.content,
        )
        assertEquals(
            "24",
            app.toolResult
                ?.jsonObject
                ?.get("structuredContent")
                ?.jsonObject
                ?.get("tempC")
                ?.jsonPrimitive
                ?.content,
        )
    }

    @Test
    fun decodesAnnotationsAndIgnoresUnknownFields() {
        val ui =
            messageAdapter
                .fromJson(
                    "{\"user\":{\"content\":\"x\",\"annotations\":[{\"id\":\"a\",\"selector\":\"div.button\"}]},\"futureField\":1}",
                )!!
                .toUi()!!
        check(ui is com.console.mobile.data.model.UserMessage)
        assertEquals("x", ui.content)
        assertEquals(1, ui.annotations.size)
        assertEquals("a", ui.annotations[0].id)
        assertEquals("div.button", ui.annotations[0].selector)
    }

    @Test
    fun serializesBytesAsBase64() {
        // Tool arguments cross as raw JSON bytes (base64 on the wire).
        val encoded =
            messageAdapter.toJson(
                WireMessage(
                    message =
                        WireMessage.Message.Assistant(
                            console.v1.AgentAssistantMessage(
                                id = "m1",
                                content =
                                    listOf(
                                        console.v1.AssistantContentPart(
                                            part =
                                                console.v1.AssistantContentPart.Part.ToolCall(
                                                    WireToolCall(
                                                        id = "c1",
                                                        name = "read_file",
                                                        arguments = okio.Buffer().writeUtf8("{\"path\":\"/a\"}").readByteString(),
                                                    ),
                                                ),
                                        ),
                                    ),
                                stop_reason = "stop",
                            ),
                        ),
                ),
            )
        assertTrue("unexpected encoding: $encoded", encoded.contains("eyJwYXRoIjoiL2EifQ=="))
    }
}

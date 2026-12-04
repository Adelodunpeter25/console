package com.console.mobile

import com.console.mobile.core.chat.isGenericTitle
import com.console.mobile.core.chat.isSessionTitlePending
import console.v1.SessionListItem
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class TitlePendingTest {
    private fun pending(title: String, titlePending: Boolean): Boolean =
        isSessionTitlePending(
            SessionListItem(
                id = "s1",
                title = title,
                title_pending = titlePending,
                status = "done",
            ),
        )

    @Test
    fun placeholderListMatchesServer() {
        assertTrue(isGenericTitle(""))
        assertTrue(isGenericTitle("  New Chat  "))
        assertTrue(isGenericTitle("New Session"))
        assertTrue(isGenericTitle("New mobile session"))
        assertTrue(isGenericTitle("Untitled"))
        assertFalse(isGenericTitle("manual rename"))
    }

    @Test
    fun freshEmptySessionIsNotPending() {
        assertFalse(pending("New Chat", false))
    }

    @Test
    fun pendingAfterFirstPrompt() {
        assertTrue(pending("New Session", true))
        assertTrue(pending("New Chat", true))
    }

    @Test
    fun generatedTitleIsNotPending() {
        assertFalse(pending("Fix flaky spec", false))
    }
}
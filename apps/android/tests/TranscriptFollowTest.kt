package com.console.mobile

import com.console.mobile.feature.chat.TranscriptFollow
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The transcript only re-anchors to the newest message on a keyboard-driven
 * viewport shrink while the reader is still following it — a restored
 * mid-transcript position must not be yanked to the bottom.
 */
class TranscriptFollowTest {
    @Test
    fun newItemsPullTheReaderDown() {
        assertTrue(TranscriptFollow.shouldScroll(hasNewItems = true, viewportShrank = false, activeRun = false))
    }

    @Test
    fun shrinkingViewportPullsTheReaderDown() {
        // The keyboard opening: no new item, no resize, just less room.
        assertTrue(TranscriptFollow.shouldScroll(hasNewItems = false, viewportShrank = true, activeRun = false))
    }

    @Test
    fun idleTranscriptIsLeftAlone() {
        assertFalse(TranscriptFollow.shouldScroll(hasNewItems = false, viewportShrank = false, activeRun = false))
    }

    @Test
    fun anActiveRunKeepsPullingWithoutNewItems() {
        // The streaming footer grows in place rather than adding an item.
        assertTrue(TranscriptFollow.shouldScroll(hasNewItems = false, viewportShrank = false, activeRun = true))
    }
}

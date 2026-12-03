package com.console.mobile

import com.console.mobile.data.repo.pickSettingsServer
import com.console.mobile.data.store.SettingsSelectionHolder
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** The Settings server pick is remembered, and a stale pick never breaks the page. */
class SettingsSelectionTest {
    @Test
    fun theStoredPickIsTheStartingSelection() {
        val holder = SettingsSelectionHolder(initial = "b")
        assertEquals("b", holder.selected.value)
        assertEquals("b", pickSettingsServer(holder.selected.value, listOf("a", "b")))
    }

    @Test
    fun picking_aServer_isPersisted() {
        val saved = mutableListOf<String?>()
        val holder = SettingsSelectionHolder(initial = null, persist = { saved += it })
        holder.select("b")
        holder.select("a")
        assertEquals(listOf<String?>("b", "a"), saved)
        assertEquals("a", holder.selected.value)
    }

    @Test
    fun aStoredPickForAServerThatWasRemovedFallsBackToTheFirst() {
        val holder = SettingsSelectionHolder(initial = "gone")
        assertEquals("a", pickSettingsServer(holder.selected.value, listOf("a", "b")))
    }

    @Test
    fun nothingStoredOpensOnTheFirstSavedServer() {
        val holder = SettingsSelectionHolder(initial = null)
        assertEquals("a", pickSettingsServer(holder.selected.value, listOf("a", "b")))
        assertNull(pickSettingsServer(holder.selected.value, emptyList()))
    }
}

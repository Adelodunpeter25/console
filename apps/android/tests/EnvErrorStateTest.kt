package com.console.mobile

import com.console.mobile.data.store.ProjectStateHolder
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** A server whose list failed to load is remembered until it loads again or is removed. */
class EnvErrorStateTest {
    @Test
    fun failureIsRecordedAndClearedOnSuccess() {
        val holder = ProjectStateHolder()
        holder.setServerError("a", "refused")
        holder.setServerError("b", "timeout")
        assertEquals(setOf("a", "b"), holder.state.value.unreachable)
        holder.setServerError("a", null)
        assertEquals(setOf("b"), holder.state.value.unreachable)
    }

    @Test
    fun removingAServerForgetsItsFailure() {
        val holder = ProjectStateHolder()
        holder.setServerError("a", "refused")
        holder.removeServer("a")
        assertTrue(holder.state.value.unreachable.isEmpty())
        assertNull(holder.state.value.error)
    }

    @Test
    fun loadingIsTrackedPerServer() {
        val holder = ProjectStateHolder()
        holder.setServerLoading("a", true)
        holder.setServerLoading("b", true)
        holder.setServerLoading("a", false)
        assertEquals(setOf("b"), holder.state.value.loadingServers)
        assertTrue(holder.state.value.sessionsLoading)
    }
}

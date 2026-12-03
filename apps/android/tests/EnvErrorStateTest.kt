package com.console.mobile

import com.console.mobile.data.store.ProjectStateHolder
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** A server whose list failed to load is remembered until it loads again or is removed. */
class EnvErrorStateTest {
    @Test
    fun failureIsRecordedAndClearedOnSuccess() {
        val holder = ProjectStateHolder()
        holder.setEnvError("a", true)
        holder.setEnvError("b", true)
        assertEquals(setOf("a", "b"), holder.state.value.envErrors)
        holder.setEnvError("a", false)
        assertEquals(setOf("b"), holder.state.value.envErrors)
    }

    @Test
    fun removingAServerForgetsItsFailure() {
        val holder = ProjectStateHolder()
        holder.setEnvError("a", true)
        holder.removeEnv("a")
        assertTrue(holder.state.value.envErrors.isEmpty())
    }
}

package com.console.mobile

import com.squareup.moshi.Moshi
import com.squareup.wire.WireJsonAdapterFactory
import console.v1.GitCommitFilesResponse
import console.v1.GitCommitsResponse
import console.v1.GitDiffResponse
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

/**
 * Golden-fixture tests for the commit picker payloads. Fixtures live in
 * proto/testdata/git and are shared by Go, Rust, and Kotlin.
 */
class GitCommitsFixtureTest {
    private val moshi: Moshi =
        Moshi
            .Builder()
            .add(WireJsonAdapterFactory())
            .build()
    private val commitsAdapter = moshi.adapter(GitCommitsResponse::class.java)
    private val filesAdapter = moshi.adapter(GitCommitFilesResponse::class.java)
    private val diffAdapter = moshi.adapter(GitDiffResponse::class.java)

    private fun fixture(name: String): String = File("../../../proto/testdata/git/$name").readText().trim()

    @Test
    fun decodesCommitLog() {
        val msg = commitsAdapter.fromJson(fixture("log.json"))!!
        assertTrue(msg.is_git_repository)
        assertEquals(2, msg.commits.size)
        val head = msg.commits[0]
        assertEquals("1111111111111111111111111111111111111111", head.sha)
        assertEquals("1111111", head.short_sha)
        assertEquals("Add the picker", head.subject)
        assertEquals("Ada Lovelace", head.author)
        assertEquals("2026-01-02T03:04:05Z", head.date)
        // Newest first is the server's contract; the picker relies on it.
        assertEquals("Initial commit", msg.commits[1].subject)
    }

    @Test
    fun decodesPaginatedLog() {
        val page = commitsAdapter.fromJson(fixture("log_page.json"))!!
        assertEquals(1, page.commits.size)
        assertTrue(page.has_more)
        assertEquals("1111111111111111111111111111111111111111", page.next_cursor)
    }

    @Test
    fun decodesSearchResults() {
        val hits = commitsAdapter.fromJson(fixture("log_search.json"))!!
        assertEquals(1, hits.commits.size)
        assertEquals("picker: handle merges", hits.commits[0].subject)
        // A single short page claims no more, and omits the cursor key entirely.
        assertFalse(hits.has_more)
        assertNull(hits.next_cursor)
    }

    @Test
    fun decodesEmptyLog() {
        val msg = commitsAdapter.fromJson(fixture("log_empty.json"))!!
        assertTrue(msg.is_git_repository)
        assertTrue(msg.commits.isEmpty())
    }

    @Test
    fun decodesCommitFiles() {
        val msg = filesAdapter.fromJson(fixture("commit_files.json"))!!
        assertEquals(2, msg.files.size)
        assertEquals("M", msg.files[0].status)
        assertEquals(2, msg.files[0].additions)
        // A pure rename reports no line counts at all.
        assertEquals("R", msg.files[1].status)
        assertEquals(0, msg.files[1].additions)
        assertEquals(0, msg.files[1].deletions)
    }

    @Test
    fun decodesDiffWithCommitAndWorkingTree() {
        val withCommit = diffAdapter.fromJson(fixture("diff_with_commit.json"))!!
        assertEquals("1111111", withCommit.commit_sha)
        assertNull(withCommit.parsed_diff) // header-only diff: no hunks parsed

        // A working-tree diff omits the sha entirely.
        val worktree = diffAdapter.fromJson(fixture("diff.json"))!!
        assertNull(worktree.commit_sha)
    }
}

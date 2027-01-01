package com.console.mobile

import com.squareup.moshi.Moshi
import com.squareup.wire.WireJsonAdapterFactory
import console.v1.LinkedPullRequest
import console.v1.MergePullRequestResponse
import console.v1.LinkedSession
import console.v1.PullRequestDetail
import console.v1.PullRequestFileDiffResponse
import console.v1.PullRequestFilesResponse
import console.v1.PullRequestListResponse
import console.v1.PullRequestSummary
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

/**
 * Golden-fixture tests for the pull-request domain
 * (proto/console/v1/pull_requests.proto). Fixtures live in
 * proto/testdata/pull_requests and are shared by Go, Rust, and Kotlin.
 */
class PullRequestFixtureTest {
    private val moshi: Moshi =
        Moshi
            .Builder()
            .add(WireJsonAdapterFactory())
            .build()

    private fun fixture(name: String): String = File("../../../proto/testdata/pull_requests/$name").readText().trim()

    @Test
    fun decodesGoldenSummaryFixture() {
        val summary = moshi.adapter(PullRequestSummary::class.java).fromJson(fixture("summary.json"))!!
        assertEquals(12, summary.number)
        assertEquals("octo", summary.repo_owner)
        assertEquals(42, summary.additions)
    }

    @Test
    fun decodesGoldenDetailFixture() {
        val detail = moshi.adapter(PullRequestDetail::class.java).fromJson(fixture("detail.json"))!!
        assertNotNull(detail.summary)
        assertEquals("abc123def", detail.head_ref_oid)
    }

    @Test
    fun decodesGoldenFilesFixture() {
        val files = moshi.adapter(PullRequestFilesResponse::class.java).fromJson(fixture("files.json"))!!
        assertEquals(2, files.files.size)
        assertEquals("src/retry.go", files.files[0].filename)
        assertEquals("go", files.files[0].icon_key)
        assertEquals("image", files.files[1].icon_key)
        assertFalse(files.has_more)
        assertEquals("", files.cursor)
    }

    @Test
    fun decodesGoldenFileDiffFixture() {
        val diff = moshi.adapter(PullRequestFileDiffResponse::class.java).fromJson(fixture("file_diff.json"))!!
        assertEquals("src/retry.go", diff.filename)
        assertEquals(3, diff.parsed_diff?.lines?.size)
        assertEquals(1, diff.parsed_diff?.added)
    }

    @Test
    fun decodesGoldenListFixture() {
        val list = moshi.adapter(PullRequestListResponse::class.java).fromJson(fixture("list.json"))!!
        assertEquals(2, list.pull_requests.size)
        assertEquals(12, list.pull_requests[0].number)
        assertTrue(list.has_more)
        assertEquals("cur-2", list.cursor)
    }

    @Test
    fun decodesGoldenLinkFixture() {
        val raw = fixture("linked_pull_request.json")
        val pr = moshi.adapter(LinkedPullRequest::class.java).fromJson(raw)!!
        assertEquals("octo", pr.repo_owner)
        assertEquals(12, pr.number)
        assertEquals("branch", pr.source)
        assertEquals("Add retry", pr.summary!!.title)
        val session = moshi.adapter(LinkedSession::class.java).fromJson(fixture("linked_session.json"))!!
        assertEquals("s-1", session.id)
        assertEquals(1780000000000L, session.settled_at)
    }

    @Test
    fun decodesGoldenSummaryCrossRepositoryFixture() {
        val summary = moshi.adapter(PullRequestSummary::class.java).fromJson(fixture("summary.json"))!!
        assertTrue(summary.is_cross_repository)
    }

    @Test
    fun decodesGoldenMergeResponseFixture() {
        val resp = moshi.adapter(MergePullRequestResponse::class.java).fromJson(fixture("merge_response.json"))!!
        assertEquals("squash", resp.method)
        assertTrue(resp.branch_deleted)
    }
}

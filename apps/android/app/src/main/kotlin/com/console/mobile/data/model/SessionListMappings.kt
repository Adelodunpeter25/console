package com.console.mobile.data.model

import console.v1.SessionHeader
import console.v1.SessionListItem

/** Convert a freshly fetched full header into the cached list row shape. */
fun SessionHeader.toList(): SessionListItem =
    SessionListItem(
        id = id,
        title = title,
        cwd = cwd,
        project_id = project_id,
        created_at = created_at,
        updated_at = updated_at,
        status = status,
        deleted_at = deleted_at,
        worktree = worktree,
        box = box,
        launch_kind = launch_kind,
        pinned_at = pinned_at,
        settled_at = settled_at,
        snoozed_until = snoozed_until,
        unread = unread,
        launch_state = launch_state,
        title_pending = title_pending,
        row_status = row_status,
        read_action = read_action,
        parent_session_id = parent_session_id,
        pilot = pilot,
        pilot_project_ids = pilot_project_ids,
    )

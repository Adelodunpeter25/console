//! Session notification state and decisions.

use std::collections::HashMap;

use console_core::{
    NotificationDecision, NotificationEvent, SessionListItem, WakeRecord, badge_count,
    decide_notification, dock_badge_label, normalize_notification_title, notification_ident,
    parse_session_id_from_ident,
};

const MAX_WAKE_RECORDS: usize = 16;
const WAKE_GRACE_SECS: i64 = 5;
const SCHEDULED_AUTOMATION: &str = "Scheduled automation running";
const WEBHOOK_EVENT: &str = "Webhook event received";

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum NotificationKind {
    Resumed,
    Suggestions,
    ReadState,
    SessionDeleted,
    BackgroundWork,
    Banner,
}

impl NotificationKind {
    pub fn from_event(event: &NotificationEvent) -> Self {
        match event.kind.as_str() {
            "resumed" => Self::Resumed,
            "suggestions" => Self::Suggestions,
            "read_state" => Self::ReadState,
            "session_deleted" => Self::SessionDeleted,
            "background_work" => Self::BackgroundWork,
            _ => Self::Banner,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Banner {
    pub session_id: String,
    pub title: String,
    pub body: String,
    pub ident: String,
}

impl Banner {
    pub fn new(event: &NotificationEvent) -> Self {
        Self {
            session_id: event.session_id.clone(),
            title: normalize_notification_title(&event.title),
            body: banner_body(&event.subtitle, &event.body),
            ident: notification_ident(&event.session_id),
        }
    }
}

pub fn banner_body(subtitle: &str, body: &str) -> String {
    match (subtitle.is_empty(), body.is_empty()) {
        (_, true) => subtitle.to_owned(),
        (true, _) => body.to_owned(),
        _ => format!("{subtitle}\n{body}"),
    }
}

pub fn is_background_wake(message: &str) -> bool {
    !message.is_empty() && message != SCHEDULED_AUTOMATION && message != WEBHOOK_EVENT
}

#[derive(Clone, Debug, Default)]
pub struct NotificationState {
    wake_records: HashMap<String, Vec<WakeRecord>>,
    wake_boundary_pushed_at: HashMap<String, i64>,
}

impl NotificationState {
    pub fn record_wake(&mut self, session_id: &str, message: &str, at: i64) -> bool {
        if session_id.is_empty() || !is_background_wake(message) {
            return false;
        }
        let records = self.wake_records.entry(session_id.to_owned()).or_default();
        if records
            .last()
            .is_some_and(|record| record.at >= at - WAKE_GRACE_SECS)
        {
            return false;
        }
        records.push(WakeRecord::new(message.to_owned(), at));
        if records.len() > MAX_WAKE_RECORDS {
            records.drain(..records.len() - MAX_WAKE_RECORDS);
        }
        true
    }

    pub fn last_wake_at(&self, session_id: &str) -> Option<i64> {
        self.wake_records
            .get(session_id)
            .and_then(|records| records.last())
            .map(|record| record.at)
    }

    pub fn wake_at_for_resume(&self, session_id: &str) -> Option<i64> {
        self.last_wake_at(session_id)
    }

    pub fn pending_boundary(&self, session_id: &str) -> Option<(String, i64)> {
        self.wake_records.get(session_id).and_then(|records| {
            records
                .last()
                .filter(|record| {
                    record.at
                        > self
                            .wake_boundary_pushed_at
                            .get(session_id)
                            .copied()
                            .unwrap_or(i64::MIN)
                })
                .map(|record| (record.message.clone(), record.at))
        })
    }

    pub fn mark_boundary_pushed(&mut self, session_id: &str, at: i64) {
        self.wake_boundary_pushed_at
            .insert(session_id.to_owned(), at);
    }

    pub fn forget_session(&mut self, session_id: &str) {
        self.wake_records.remove(session_id);
        self.wake_boundary_pushed_at.remove(session_id);
    }
}

pub fn decide(viewing_session_id: Option<&str>, event: &NotificationEvent) -> NotificationDecision {
    decide_notification(viewing_session_id, &event.session_id)
}

pub fn session_id_from_click(tag: &str) -> Option<String> {
    parse_session_id_from_ident(tag)
}

pub fn badge_label(sessions: &[SessionListItem]) -> Option<String> {
    dock_badge_label(badge_count(sessions))
}

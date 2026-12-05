//! Server-wide realtime event envelope (`GET /api/events`).
//!
//! Generated from proto/console/v1/bus.proto so the desktop decodes exactly
//! what the server and the other clients do.
pub use console_proto::{BusEvent, BusReset};

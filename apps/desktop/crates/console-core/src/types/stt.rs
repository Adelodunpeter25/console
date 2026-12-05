//! Speech-to-text DTOs mirroring the server's `/api/stt` contracts.
//!
//! The wire types are shared protobuf (console_proto, see
//! proto/console/v1/stt.proto) and re-exported below. The status carries
//! only *which providers* are configured, which one is active, and where the
//! credentials came from — never a key, which lives on the server and is not
//! readable through any endpoint.

pub use console_proto::{SetSttConfigResponse, SttAccountStatus, SttStatus, SttTranscript};

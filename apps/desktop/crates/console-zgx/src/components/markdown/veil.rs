//! Streaming fade-in.
//!
//! The GPUI transcript fades newly arrived text in through a `RowVeil`; zgx
//! has no equivalent, so nothing is ported here. Streaming itself — reparsing
//! only the tail and closing hanging inline markers — lives in
//! [`super::parser::IncrementalParser`].

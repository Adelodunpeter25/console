//! Reopening a chat downloads only the turns that changed.
//!
//! A bootstrap names every turn on its page by fingerprint. The next request
//! sends the fingerprints of the saved copy, the server leaves those turns out,
//! and the full body is put back together here. It works on the encoded fields,
//! so a field this build does not know yet survives in the saved copy.

use std::collections::HashMap;

// Field numbers of `SessionBootstrapResponse`.
const CHANGES: u64 = 5;
const TURNS: u64 = 13;
const TURN_HASHES: u64 = 15;
const CHANGES_HASH: u64 = 16;

#[derive(Default)]
struct Parts<'a> {
    /// Encoded fields, tag included.
    turns: Vec<&'a [u8]>,
    changes: Vec<&'a [u8]>,
    rest: Vec<&'a [u8]>,
    turn_hashes: Vec<&'a str>,
    changes_hash: &'a str,
}

fn varint(bytes: &[u8], at: &mut usize) -> Option<u64> {
    let mut value = 0u64;
    for shift in (0..64).step_by(7) {
        let byte = *bytes.get(*at)?;
        *at += 1;
        value |= u64::from(byte & 0x7f) << shift;
        if byte < 0x80 {
            return Some(value);
        }
    }
    None
}

fn split(body: &[u8]) -> Option<Parts<'_>> {
    let mut parts = Parts::default();
    let mut at = 0;
    while at < body.len() {
        let start = at;
        let key = varint(body, &mut at)?;
        let mut content = at;
        match key & 7 {
            0 => {
                varint(body, &mut at)?;
            }
            1 => at += 8,
            2 => {
                let len = usize::try_from(varint(body, &mut at)?).ok()?;
                content = at;
                at = at.checked_add(len)?;
            }
            5 => at += 4,
            _ => return None,
        }
        let field = body.get(start..at)?;
        let text = || std::str::from_utf8(&body[content..at]).ok();
        match key >> 3 {
            TURNS => parts.turns.push(field),
            CHANGES => parts.changes.push(field),
            number => {
                match number {
                    TURN_HASHES => parts.turn_hashes.push(text()?),
                    CHANGES_HASH => parts.changes_hash = text()?,
                    _ => {}
                }
                parts.rest.push(field);
            }
        }
    }
    Some(parts)
}

/// The query naming what `saved` already holds, or None when it cannot be
/// built on: an older server's reply carries no fingerprints.
pub fn known_query(saved: &[u8]) -> Option<String> {
    let parts = split(saved)?;
    if parts.turn_hashes.is_empty() || parts.turn_hashes.len() != parts.turns.len() {
        return None;
    }
    Some(format!(
        "have={}&haveChanges={}",
        parts.turn_hashes.join(","),
        parts.changes_hash
    ))
}

/// The full body: `reply` with whatever it left out taken from `saved`. None
/// when the two do not add up, and the chat has to be fetched whole.
pub fn merge(saved: &[u8], reply: &[u8]) -> Option<Vec<u8>> {
    let old = split(saved)?;
    let new = split(reply)?;
    // An older server ignored the query and sent everything.
    if new.turn_hashes.is_empty() {
        return Some(reply.to_vec());
    }
    let known: HashMap<&str, &[u8]> = old.turn_hashes.into_iter().zip(old.turns).collect();
    let mut sent = new.turns.into_iter();
    let mut body = new.rest.concat();
    for hash in new.turn_hashes {
        let turn = match known.get(hash) {
            Some(turn) => turn,
            None => sent.next()?,
        };
        body.extend_from_slice(turn);
    }
    if sent.next().is_some() {
        return None;
    }
    let changes = if new.changes_hash == old.changes_hash {
        old.changes
    } else {
        new.changes
    };
    body.extend(changes.concat());
    Some(body)
}

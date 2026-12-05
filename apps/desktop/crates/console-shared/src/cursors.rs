//! Event-bus resume cursor rules, independent of transport and state storage.

pub fn advance(current: Option<i64>, seq: Option<i64>) -> Option<i64> {
    let Some(seq) = seq.filter(|seq| *seq > 0) else {
        return current;
    };
    match current {
        Some(current) if seq <= current => Some(current),
        _ => Some(seq),
    }
}

pub fn reset(seq: i64) -> i64 {
    seq
}

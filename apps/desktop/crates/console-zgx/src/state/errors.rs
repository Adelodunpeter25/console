use zgx::reactive::Signal;

pub const MAX_ERRORS: usize = 8;

pub fn push(errors: Signal<Vec<String>>, message: impl Into<String>) {
    errors.update(|list| {
        list.push(message.into());
        if list.len() > MAX_ERRORS {
            list.remove(0);
        }
    });
}

pub fn clear(errors: Signal<Vec<String>>) {
    errors.set(Vec::new());
}

pub fn latest(errors: &Signal<Vec<String>>) -> String {
    errors.with_untracked(|list| list.last().cloned().unwrap_or_default())
}

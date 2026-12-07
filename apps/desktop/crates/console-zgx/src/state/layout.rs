use zgx::reactive::Signal;

pub const SIDEBAR_MIN_WIDTH: f32 = 180.;
pub const SIDEBAR_MAX_WIDTH: f32 = 520.;
pub const SIDEBAR_DEFAULT_WIDTH: f32 = 260.;
pub const SIDEBAR_ROW_HEIGHT: f32 = 55.;

pub fn toggle_section(collapsed: Signal<Vec<String>>, key: String) {
    collapsed.update(|keys| {
        if let Some(at) = keys.iter().position(|each| each == &key) {
            keys.remove(at);
        } else {
            keys.push(key);
        }
    });
}

pub fn is_collapsed(keys: &[String], key: &str) -> bool {
    keys.iter().any(|each| each == key)
}

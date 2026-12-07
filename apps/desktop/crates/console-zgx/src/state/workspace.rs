#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tab {
    pub id: usize,
    pub title: String,
}

pub fn next_id(tabs: &[Tab]) -> usize {
    tabs.iter().map(|tab| tab.id).max().unwrap_or(0) + 1
}

pub fn add(tabs: &mut Vec<Tab>, title: impl Into<String>) -> usize {
    let id = next_id(tabs);
    tabs.push(Tab {
        id,
        title: title.into(),
    });
    id
}

pub fn reorder(tabs: &mut Vec<Tab>, dragged: usize, target: usize) {
    if dragged == target {
        return;
    }
    let Some(from) = tabs.iter().position(|tab| tab.id == dragged) else {
        return;
    };
    let moved = tabs.remove(from);
    let to = tabs
        .iter()
        .position(|tab| tab.id == target)
        .unwrap_or(tabs.len());
    tabs.insert(to, moved);
}

pub fn close(tabs: &mut Vec<Tab>, id: usize) {
    if let Some(at) = tabs.iter().position(|tab| tab.id == id) {
        tabs.remove(at);
    }
}

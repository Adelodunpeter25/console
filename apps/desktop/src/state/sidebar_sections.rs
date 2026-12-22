//! Which sidebar sections are collapsed. Owned apart from the root app so the
//! sidebar's view-state has one home and one set of toggles.

use std::collections::HashSet;
use std::rc::Rc;

pub struct SidebarSections {
    /// Collapsed project sections (project id, or "none"). Cloned per frame as
    /// a refcount bump.
    pub projects: Rc<HashSet<String>>,
    pub pinned: bool,
    pub workspaces: bool,
    pub settled: bool,
    pub snoozed: bool,
}

impl SidebarSections {
    pub fn new(projects: impl IntoIterator<Item = String>, pinned: bool, workspaces: bool) -> Self {
        Self {
            projects: Rc::new(projects.into_iter().collect()),
            pinned,
            workspaces,
            settled: true,
            snoozed: true,
        }
    }

    pub fn toggle_project(&mut self, key: String) {
        let projects = Rc::make_mut(&mut self.projects);
        if !projects.remove(&key) {
            projects.insert(key);
        }
    }

    pub fn toggle_pinned(&mut self) {
        self.pinned = !self.pinned;
    }

    pub fn toggle_workspaces(&mut self) {
        self.workspaces = !self.workspaces;
    }

    pub fn toggle_settled(&mut self) {
        self.settled = !self.settled;
    }

    pub fn toggle_snoozed(&mut self) {
        self.snoozed = !self.snoozed;
    }
}

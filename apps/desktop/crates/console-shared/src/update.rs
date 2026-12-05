//! Build-number comparison shared by update checks on both clients.

pub fn is_newer_than(new_build: i64, installed_build: i64) -> bool {
    new_build > installed_build
}

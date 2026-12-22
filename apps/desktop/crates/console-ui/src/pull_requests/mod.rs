//! Pull requests page: a filtered list of every PR the connected GitHub token
//! can see, and a detail view with checks, reviews, comments, files and merge.
//!
//! The server owns every presentation field (status label, merge readiness), so
//! this only picks colours and lays out what it is given.

mod detail;
mod filters;
mod list;
mod view;

pub use filters::PullRequestFilters;
pub use view::{FiltersChanged, PickedServer, PullRequestServer, PullRequestsView};

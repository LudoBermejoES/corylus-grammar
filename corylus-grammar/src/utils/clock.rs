//! The time limit of a check.

use std::time::Instant;

/// Asked before each piece of work, also from the threads that run the rules. The caller
/// leaves out its piece of work once the time has passed.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Clock {
    pub(crate) deadline: Option<Instant>,
}

impl Clock {
    pub(crate) fn over(&self) -> bool {
        self.deadline.map_or(false, |deadline| Instant::now() >= deadline)
    }

    /// For the step `i` of a loop whose steps are too short to ask the time in each.
    pub(crate) fn over_at(&self, i: usize) -> bool {
        i % 64 == 63 && self.over()
    }
}

/// For the callers without a time limit.
pub(crate) static ENDLESS: Clock = Clock { deadline: None };

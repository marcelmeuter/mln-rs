//! Settings for tests that no host has a use for. Built only with the
//! `testing` feature, and hidden from the documentation: they aren't API.

/// The display refreshes that a test gives the frame pacers of the
/// platform's display ([`FramePacer::new`](crate::frame_pacer::FramePacer::new)
/// and `for_view`) that its thread makes, in place of the display, which
/// calls back at no refresh while it sleeps. A refresh of the display that
/// comes first calls the waiters back as the test's would, so a test that
/// waits for its waiters' calls passes whether the display sleeps or not.
/// Tests that run at once on threads of one process refresh only their own
/// pacers.
#[cfg(any(target_os = "macos", target_os = "ios", target_os = "tvos"))]
pub struct DisplayRefreshes(crate::frame_pacer::Refreshes);

#[cfg(any(target_os = "macos", target_os = "ios", target_os = "tvos"))]
impl DisplayRefreshes {
    /// Refreshes that answer the pacers that this thread makes, when they
    /// schedule a refresh from now on.
    #[must_use]
    #[expect(clippy::new_without_default, reason = "it counts the schedules from its making")]
    pub fn new() -> Self {
        DisplayRefreshes(crate::frame_pacer::Refreshes::new())
    }

    /// Waits until one of this thread's pacers schedules a refresh since the
    /// last one, then refreshes each of their display links that waits for
    /// one at `time` on its thread, as the display would.
    ///
    /// # Errors
    ///
    /// When the display links' thread can't start, or the refresh panicked.
    pub fn refresh_when_scheduled(&mut self, time: std::time::Duration) -> Result<(), mln_style::error::Error> {
        self.0.refresh_when_scheduled(time)
    }
}

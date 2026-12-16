//! A continuous map stepped frame by frame as a display does, on a held
//! frame clock.

use mln_rs::mln_engine::map::{MapEvent, MapMode, RenderFrameStatus};
use mln_rs::{DemandMode, FrameDisposition, FrameResult};

use super::{FRAME, StillMap, StillOptions};

/// Whether `event` reports that the map went idle.
pub(crate) fn is_idle(event: &MapEvent) -> bool {
    matches!(event, MapEvent::Idle)
}

/// A [`StillMap`] of a continuous map whose frame clock is held.
pub(crate) struct Display {
    still: StillMap,
}

impl std::ops::Deref for Display {
    type Target = StillMap;

    fn deref(&self) -> &StillMap {
        &self.still
    }
}

impl std::ops::DerefMut for Display {
    fn deref_mut(&mut self) -> &mut StillMap {
        &mut self.still
    }
}

impl Display {
    /// A continuous map as `options` say, whatever their mode, with its first
    /// frame already drawn on its held clock.
    pub(crate) fn new(options: StillOptions) -> Display {
        let mut display = Display { still: StillMap::new(StillOptions { mode: MapMode::Continuous, ..options }) };
        display.frame(DemandMode::Force);
        display
    }

    /// Demands a frame in `mode`, returning its result and (if rendered) its
    /// reported status.
    pub(crate) fn frame(&mut self, mode: DemandMode) -> (FrameResult, Option<RenderFrameStatus>) {
        let result = self.still.frame_with(mode);
        let status = (result.disposition == FrameDisposition::Rendered).then(|| self.still.frame_status(&result));
        (result, status)
    }

    /// Draws each frame that the map asks for until `done` accepts the status
    /// of one, or `stop` accepts the events from the `since`th on while the
    /// map has no pending update. Returns the statuses of the frames rendered.
    #[track_caller]
    pub(crate) fn frames_until(
        &mut self,
        since: usize,
        mut stop: impl FnMut(&[MapEvent]) -> bool,
        mut done: impl FnMut(&RenderFrameStatus) -> bool,
    ) -> Vec<RenderFrameStatus> {
        let mut statuses = Vec::new();
        loop {
            self.pump();
            if !self.map.has_pending_update() && stop(&self.events[since..]) {
                return statuses;
            }
            if self.map.has_pending_update()
                && let (_, Some(status)) = self.frame(DemandMode::IfChanged)
            {
                let (finished, animating) = (done(&status), status.needs_repaint);
                statuses.push(status);
                if finished {
                    return statuses;
                }
                if animating {
                    self.advance(FRAME);
                }
                continue;
            }
            if stop(&self.events[since..]) {
                return statuses;
            }
            self.wait_wake();
        }
    }

    /// Draws the frames that the map asks for until it goes idle. Returns the
    /// statuses of the frames that rendered.
    #[track_caller]
    pub(crate) fn settle(&mut self) -> Vec<RenderFrameStatus> {
        let since = self.event_count();
        self.settle_since(since)
    }

    /// [`settle`](Self::settle), once the map went idle after its `since`th
    /// event.
    #[track_caller]
    pub(crate) fn settle_since(&mut self, since: usize) -> Vec<RenderFrameStatus> {
        self.frames_until(since, |events| events.iter().any(is_idle), |_| false)
    }

    /// The number of events recorded so far.
    pub(crate) fn event_count(&self) -> usize {
        self.events.len()
    }
}

use std::sync::Arc;
use std::time::Duration;

use crate::collections::VecSet;
#[cfg(doc)]
use crate::constants::DEFAULT_STYLE_TRANSITION_EASE;
use crate::conversion::{Converter, Convertible, Error};
use crate::expression::{CubicBezierInterpolator, GlobalStateMap};
use crate::feature::{Value, ValueObject};
use crate::time::Instant;

/// A transition's timing: the style's default transition, as its root
/// `transition` sets it, or a property's own, as a layer's `*-transition`
/// sets it. The style's default fills in what a property's own leaves unset.
#[derive(Clone, Copy, Debug, Default, PartialEq, mln_wire::Wire)]
pub struct PropertyTransition {
    pub duration: Option<Duration>,
    pub delay: Option<Duration>,
}

impl PropertyTransition {
    #[must_use]
    pub(crate) fn with_duration(duration: Duration) -> Self {
        PropertyTransition { duration: Some(duration), delay: None }
    }

    /// This transition, with `defaults` for what it leaves unset.
    #[must_use]
    pub(crate) fn merged(&self, defaults: &PropertyTransition) -> PropertyTransition {
        PropertyTransition { duration: self.duration.or(defaults.duration), delay: self.delay.or(defaults.delay) }
    }

    #[must_use]
    pub(crate) fn is_defined(&self) -> bool {
        self.duration.is_some() || self.delay.is_some()
    }

    #[must_use]
    pub(crate) fn serialize(&self) -> Value {
        let mut result = ValueObject::new();
        // Whole milliseconds, as integers.
        let millis = |duration: Duration| Value::Int(i64::try_from(duration.as_millis()).unwrap_or(i64::MAX));
        if let Some(duration) = self.duration {
            result.insert("duration".to_owned(), millis(duration));
        }
        if let Some(delay) = self.delay {
            result.insert("delay".to_owned(), millis(delay));
        }
        Value::Object(result)
    }
}

/// How the style's transitions run, as the host sets it. A style can't set
/// these: its edits keep them, and the map that shows a style keeps them for
/// the next style that loads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HostTransitionSettings {
    /// The curve that eases the property transitions;
    /// [`DEFAULT_STYLE_TRANSITION_EASE`] when `None`.
    pub easing: Option<CubicBezierInterpolator>,
    /// Whether symbols fade in and out as their placements change.
    pub placement_transitions: bool,
}

impl Default for HostTransitionSettings {
    fn default() -> Self {
        HostTransitionSettings { easing: None, placement_transitions: true }
    }
}

/// A change of the style's global state, across which the values that read it
/// transition from what they showed before.
#[derive(Clone, Debug)]
pub struct GlobalStateChange {
    /// The state before the change, which transitions already running keep reading.
    pub prior_state: Arc<GlobalStateMap>,
    /// The keys whose values differ between the prior and the current state.
    pub changed_keys: Arc<VecSet<String>>,
    /// Whether the global state is all that changed, so only the values that
    /// read a changed key start a new transition.
    pub state_only: bool,
}

#[derive(Clone, Debug, Default)]
pub struct TransitionParameters {
    /// When the transitions start; `None` starts them ended.
    pub now: Option<Instant>,
    pub transition: PropertyTransition,
    /// The host's [`easing`](HostTransitionSettings::easing).
    pub easing: Option<CubicBezierInterpolator>,
    /// Set when the global state changed since the last transition.
    pub global_state_change: Option<GlobalStateChange>,
}

impl TransitionParameters {
    /// Parameters with the default easing and without a global-state change.
    #[must_use]
    pub fn new(now: Option<Instant>, transition: PropertyTransition) -> Self {
        TransitionParameters { now, transition, easing: None, global_state_change: None }
    }
}

/// `number` milliseconds, truncated to whole milliseconds; a negative
/// number, below the style spec's minimum of 0, gives zero, as does NaN.
fn whole_milliseconds(number: f32) -> Duration {
    Duration::from_millis(number as u64)
}

impl Converter for PropertyTransition {
    fn convert(value: &Convertible<'_>, error: &mut Error) -> Option<PropertyTransition> {
        if !value.is_object() {
            error.message = "transition must be an object".to_owned();
            return None;
        }

        let mut result = PropertyTransition::default();

        if let Some(duration) = value.object_member("duration") {
            let Some(number) = duration.to_number() else {
                error.message = "duration must be a number".to_owned();
                return None;
            };
            result.duration = Some(whole_milliseconds(number));
        }

        if let Some(delay) = value.object_member("delay") {
            let Some(number) = delay.to_number() else {
                error.message = "delay must be a number".to_owned();
                return None;
            };
            result.delay = Some(whole_milliseconds(number));
        }

        Some(result)
    }
}

//! How far a layer's particles have travelled and spun, kept as running totals
//! so that a change to their motion, such as a transition of
//! `particle-speed`, moves them smoothly from where they are.

use crate::schema::OverlayProps;

/// The period of every total the shader reads, in lattice boxes, turns, or
/// seconds. The shader rounds each particle's coefficient on a total to a
/// multiple of `1 / WRAP`, so adding `WRAP` to a total moves every particle by
/// a whole number of boxes or turns, which it can't show. Wrapping keeps the
/// totals small enough for the shader's `f32` however long the map runs.
pub(crate) const WRAP: f64 = 256.0;

/// How fast a layer's particles move, from its evaluated properties.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Rates {
    /// East, north, and up velocity along the mean travel axis, in logical
    /// pixels per second.
    pub(crate) axis_px_s: [f64; 3],
    /// Speed along each particle's own random direction, in logical pixels per
    /// second.
    pub(crate) scatter_px_s: f64,
    /// Turns per second of a particle with the fastest spin.
    pub(crate) spin_turns_s: f64,
}

impl Rates {
    pub(crate) fn new(props: &OverlayProps) -> Self {
        let direction = f64::from(props.direction_deg).to_radians();
        let elevation = f64::from(props.elevation_deg).to_radians();
        let speed = f64::from(props.speed);
        let scatter = scatter_share(f64::from(props.spread_deg));
        let along = speed * (1.0 - scatter);
        Self {
            axis_px_s: [
                along * direction.sin() * elevation.cos(),
                along * direction.cos() * elevation.cos(),
                along * elevation.sin(),
            ],
            scatter_px_s: speed * scatter,
            spin_turns_s: f64::from(props.spin_deg_s) / 360.0,
        }
    }
}

/// The share of a particle's velocity along its own random unit direction `e`
/// rather than the mean axis, for a `particle-spread` half-width in degrees.
///
/// A velocity `(1 - s) * axis + s * e` points at most `asin(s / (1 - s))` from
/// the axis, so up to 90° the share makes that angle the spread. Past 90°, the
/// share grows linearly until particles at 180° scatter in every direction.
/// The velocity stays linear in the share, which lets a spread transition
/// smoothly; particles that point away from the axis move slower.
#[must_use]
pub(crate) fn scatter_share(spread_deg: f64) -> f64 {
    let spread_deg = spread_deg.clamp(0.0, 180.0);
    if spread_deg <= 90.0 {
        let sin = spread_deg.to_radians().sin();
        sin / (1.0 + sin)
    } else {
        0.5 + 0.5 * (spread_deg - 90.0) / 90.0
    }
}

/// The simulation time of one frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum SimTime {
    /// Nanoseconds on the frame clock since the shared clock origin.
    Clock { elapsed_ns: i64 },
    /// A fixed time in seconds, from `particle-time` or a map without a frame
    /// clock.
    Fixed { secs: f64 },
}

impl SimTime {
    /// The time `particle-time` fixes, else the frame clock's, else `0`.
    pub(crate) fn new(fixed_s: Option<f32>, elapsed_ns: Option<i64>) -> Self {
        match (fixed_s, elapsed_ns) {
            (Some(secs), _) => Self::Fixed { secs: f64::from(secs) },
            (None, Some(elapsed_ns)) => Self::Clock { elapsed_ns },
            (None, None) => Self::Fixed { secs: 0.0 },
        }
    }
}

/// The totals the shader reads for one frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Totals {
    /// The rates the layer moves at in this frame, which set its streaks'
    /// tails.
    pub(crate) rates: Rates,
    /// Distance travelled along the mean axis, east, north, and up, in lattice
    /// boxes, in `[0, WRAP)`.
    pub(crate) axis_box: [f64; 3],
    /// Distance travelled along each particle's own direction, in lattice
    /// boxes, in `[0, WRAP)`.
    pub(crate) scatter_box: f64,
    /// Turns spun by a particle with the fastest spin, in `[0, WRAP)`.
    pub(crate) spin_turns: f64,
    /// How much of each particle's random starting angle shows, from `0` to
    /// `1` over the layer's first turn, so a layer that starts spinning turns
    /// its particles from upright rather than jumping to random angles.
    pub(crate) spin_settle: f64,
    /// The turbulence clock in seconds, in `[0, WRAP)`.
    pub(crate) wander_s: f64,
}

impl Totals {
    /// The totals of particles that moved at `rates` for all of `secs`.
    fn after(rates: Rates, secs: f64, box_px: f64) -> Self {
        let mut totals = Self { rates, wander_s: secs.rem_euclid(WRAP), ..Self::default() };
        totals.add(rates, secs, box_px);
        totals
    }

    fn add(&mut self, rates: Rates, secs: f64, box_px: f64) {
        for (total, rate) in self.axis_box.iter_mut().zip(rates.axis_px_s) {
            *total = (*total + rate * secs / box_px).rem_euclid(WRAP);
        }
        self.scatter_box = (self.scatter_box + rates.scatter_px_s * secs / box_px).rem_euclid(WRAP);
        let turns = rates.spin_turns_s * secs;
        self.spin_turns = (self.spin_turns + turns).rem_euclid(WRAP);
        self.spin_settle = (self.spin_settle + turns).min(1.0);
    }
}

/// One layer's running totals.
#[derive(Clone, Debug, Default)]
pub(crate) struct Travel {
    /// The clock reading and rates of the last frame on the frame clock, or
    /// `None` when the next frame starts over.
    last: Option<(i64, Rates)>,
    totals: Totals,
}

impl Travel {
    /// Advances the totals to `time` and returns them, with `rates` as the
    /// layer's motion from now on.
    ///
    /// The engine evaluates a layer again whenever its properties change, so
    /// between two frames a layer kept the rates of the first, and adding
    /// those over the gap is exact. A layer's first frame on the clock starts
    /// as though it had always moved at its rates since the shared clock
    /// origin, so layers with the same motion stay in step whenever each was
    /// added. A fixed time uses that closed form too, and the clock starts
    /// over from it when the time is no longer fixed.
    pub(crate) fn advance(&mut self, rates: Rates, time: SimTime, box_px: f64) -> Totals {
        let box_px = box_px.max(1e-6);
        match time {
            SimTime::Fixed { secs } => {
                self.last = None;
                self.totals = Totals::after(rates, secs, box_px);
            }
            SimTime::Clock { elapsed_ns } => {
                match self.last {
                    Some((last_ns, last_rates)) if elapsed_ns >= last_ns => {
                        self.totals.add(last_rates, (elapsed_ns - last_ns) as f64 * 1e-9, box_px);
                    }
                    _ => self.totals = Totals::after(rates, elapsed_ns as f64 * 1e-9, box_px),
                }
                self.totals.rates = rates;
                self.totals.wander_s = wrapped_secs(elapsed_ns);
                self.last = Some((elapsed_ns, rates));
            }
        }
        self.totals
    }
}

/// `elapsed_ns` in seconds, in `[0, WRAP)`, wrapped before it becomes a float
/// so it stays exact however long the clock runs.
fn wrapped_secs(elapsed_ns: i64) -> f64 {
    const WRAP_NS: i64 = WRAP as i64 * 1_000_000_000;
    elapsed_ns.rem_euclid(WRAP_NS) as f64 * 1e-9
}

#[cfg(test)]
mod tests {
    use approx::assert_relative_eq;

    use super::*;

    const BOX_PX: f64 = 1000.0;
    const FRAME_NS: i64 = 16_666_667;

    fn rates(speed: f64) -> Rates {
        Rates { axis_px_s: [0.0, 0.0, -speed], scatter_px_s: 0.1 * speed, spin_turns_s: 0.25 }
    }

    fn clock(elapsed_ns: i64) -> SimTime {
        SimTime::Clock { elapsed_ns }
    }

    /// How far `b` is from `a` in a wrapped total, the short way round.
    fn wrapped_step(a: f64, b: f64) -> f64 {
        (b - a + 0.5 * WRAP).rem_euclid(WRAP) - 0.5 * WRAP
    }

    #[test]
    fn sim_time_is_the_fixed_time_then_the_clock_then_zero() {
        assert_eq!(SimTime::new(Some(12.25), Some(5)), SimTime::Fixed { secs: 12.25 });
        assert_eq!(SimTime::new(None, Some(5)), SimTime::Clock { elapsed_ns: 5 });
        assert_eq!(SimTime::new(None, None), SimTime::Fixed { secs: 0.0 });
    }

    #[test]
    fn a_layer_added_later_is_in_step_with_one_that_moved_since_the_origin() {
        let mut early = Travel::default();
        let start = 3_600_000_000_000;
        for frame in 0..600 {
            early.advance(rates(500.0), clock(start + frame * FRAME_NS), BOX_PX);
        }
        let now = clock(start + 600 * FRAME_NS);
        let early = early.advance(rates(500.0), now, BOX_PX);
        let late = Travel::default().advance(rates(500.0), now, BOX_PX);

        for (a, b) in early.axis_box.into_iter().zip(late.axis_box) {
            assert_relative_eq!(wrapped_step(a, b), 0.0, epsilon = 1e-9);
        }
        assert_relative_eq!(wrapped_step(early.scatter_box, late.scatter_box), 0.0, epsilon = 1e-9);
        assert_relative_eq!(wrapped_step(early.spin_turns, late.spin_turns), 0.0, epsilon = 1e-9);
        assert_eq!(early.wander_s, late.wander_s);
    }

    #[test]
    fn a_change_of_speed_moves_particles_one_frame_at_the_old_speed() {
        let mut travel = Travel::default();
        let start = 3_600_000_000_000;
        let before = travel.advance(rates(500.0), clock(start), BOX_PX);
        let after = travel.advance(rates(50.0), clock(start + FRAME_NS), BOX_PX);
        let next = travel.advance(rates(50.0), clock(start + 2 * FRAME_NS), BOX_PX);

        let frame_s = FRAME_NS as f64 * 1e-9;
        assert_relative_eq!(
            wrapped_step(before.axis_box[2], after.axis_box[2]),
            -500.0 * frame_s / BOX_PX,
            epsilon = 1e-9
        );
        assert_relative_eq!(
            wrapped_step(after.axis_box[2], next.axis_box[2]),
            -50.0 * frame_s / BOX_PX,
            epsilon = 1e-9
        );
    }

    #[test]
    fn a_resize_moves_particles_one_frame_at_the_new_box() {
        let mut travel = Travel::default();
        let start = 3_600_000_000_000;
        let before = travel.advance(rates(500.0), clock(start), BOX_PX);
        let after = travel.advance(rates(500.0), clock(start + FRAME_NS), 2.0 * BOX_PX);

        let frame_s = FRAME_NS as f64 * 1e-9;
        assert_relative_eq!(
            wrapped_step(before.axis_box[2], after.axis_box[2]),
            -500.0 * frame_s / (2.0 * BOX_PX),
            epsilon = 1e-9
        );
    }

    #[test]
    fn totals_stay_below_the_wrap_however_long_the_clock_runs() {
        let mut travel = Travel::default();
        let year_ns = 365 * 24 * 3_600_000_000_000;
        travel.advance(rates(10_000.0), clock(year_ns), BOX_PX);
        let totals = travel.advance(rates(10_000.0), clock(year_ns + FRAME_NS), BOX_PX);

        for total in [totals.axis_box[2], totals.scatter_box, totals.spin_turns, totals.wander_s] {
            assert!((0.0..WRAP).contains(&total), "{total} is outside [0, {WRAP})");
        }
    }

    #[test]
    fn a_fixed_time_is_the_closed_form_and_the_clock_starts_over_after_it() {
        let mut travel = Travel::default();
        travel.advance(rates(500.0), clock(1_000_000_000), BOX_PX);
        travel.advance(rates(50.0), clock(2_000_000_000), BOX_PX);

        let frozen = travel.advance(rates(50.0), SimTime::Fixed { secs: 12.5 }, BOX_PX);
        assert_eq!(frozen, Totals::after(rates(50.0), 12.5, BOX_PX));

        let resumed = travel.advance(rates(50.0), clock(3_000_000_000), BOX_PX);
        assert_eq!(resumed, Totals::after(rates(50.0), 3.0, BOX_PX));
    }

    #[test]
    fn spin_settles_over_the_first_turn_and_stays_settled() {
        let mut travel = Travel::default();
        let spinning = Rates { spin_turns_s: 0.5, ..Rates::default() };
        assert_eq!(travel.advance(spinning, SimTime::Fixed { secs: 0.0 }, BOX_PX).spin_settle, 0.0);
        assert_eq!(travel.advance(spinning, SimTime::Fixed { secs: 1.0 }, BOX_PX).spin_settle, 0.5);

        travel.advance(spinning, clock(0), BOX_PX);
        travel.advance(Rates::default(), clock(4_000_000_000), BOX_PX);
        assert_eq!(travel.advance(Rates::default(), clock(8_000_000_000), BOX_PX).spin_settle, 1.0);
    }

    #[test]
    fn scatter_share_makes_the_widest_angle_the_spread_up_to_a_right_angle() {
        for spread_deg in [0.0_f64, 5.0, 18.0, 45.0, 90.0] {
            let s = scatter_share(spread_deg);
            assert_relative_eq!((s / (1.0 - s)).asin().to_degrees(), spread_deg, epsilon = 1e-9);
        }
        assert_eq!(scatter_share(180.0), 1.0);
    }
}

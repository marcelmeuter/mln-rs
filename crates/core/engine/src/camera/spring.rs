//! Closed-form harmonic spring and invertible rubber-band resistance for
//! interactive elastic camera limits.

use std::f64::consts::TAU;
use std::time::Duration;

use mln_style::error::Error;

/// Closed-form damped harmonic oscillator parameterized by natural period
/// (`response`) and `damping_ratio` (`1.0` = critically damped, `< 1.0` =
/// underdamped, `> 1.0` = overdamped).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spring {
    /// Undamped natural period (`T = 2π / ω₀`). Must be positive.
    pub response: Duration,
    /// Damping ratio (`ζ`). `1.0` settles as quickly as possible without
    /// overshoot. Must be finite and positive.
    pub damping_ratio: f64,
}

impl Default for Spring {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl Spring {
    /// Critically damped 320 ms spring, matching snappy touch rubber-band settle.
    pub const DEFAULT: Self = Self { response: Duration::from_millis(320), damping_ratio: 1.0 };

    /// Validates that `response` is positive and `damping_ratio` is finite and
    /// positive.
    pub(crate) fn validate(self) -> Result<(), Error> {
        if self.response.is_zero() || !self.damping_ratio.is_finite() || self.damping_ratio <= 0.0 {
            return Err(Error::invalid_argument("spring response and damping ratio must be finite and positive"));
        }
        Ok(())
    }

    /// Undamped angular frequency `ω₀ = 2π / response` in rad/s.
    #[must_use]
    pub fn angular_frequency(self) -> f64 {
        let secs = self.response.as_secs_f64();
        if secs <= 0.0 || !secs.is_finite() { 0.0 } else { TAU / secs }
    }

    /// Evaluates displacement `x(t)` and velocity `v(t)` around target `0` at
    /// elapsed time `t` (in seconds), starting from initial displacement `x0`
    /// and initial velocity `v0` (units/sec).
    #[must_use]
    pub fn sample(self, x0: f64, v0: f64, t: f64) -> (f64, f64) {
        if !x0.is_finite() || !v0.is_finite() || !t.is_finite() || t <= 0.0 {
            return (x0, v0);
        }
        let w0 = self.angular_frequency();
        let zeta = self.damping_ratio;
        if w0 <= 0.0 || !zeta.is_finite() || zeta <= 0.0 {
            return (0.0, 0.0);
        }

        if (zeta - 1.0).abs() < 1e-6 {
            // Critically damped: x(t) = (x0 + (v0 + w0*x0)*t) * e^(-w0*t)
            let b = v0 + w0 * x0;
            let decay = (-w0 * t).exp();
            let x = (x0 + b * t) * decay;
            let v = (v0 - w0 * b * t) * decay;
            (x, v)
        } else if zeta < 1.0 {
            // Underdamped: x(t) = e^(-zeta*w0*t) * (A*cos(wd*t) + B*sin(wd*t))
            let wd = w0 * (1.0 - zeta * zeta).sqrt();
            let a = x0;
            let b = (v0 + zeta * w0 * x0) / wd;
            let decay = (-zeta * w0 * t).exp();
            let (sin, cos) = (wd * t).sin_cos();
            let x = decay * (a * cos + b * sin);
            let v = decay * ((b * wd - zeta * w0 * a) * cos - (a * wd + zeta * w0 * b) * sin);
            (x, v)
        } else {
            // Overdamped: x(t) = c1*e^(r1*t) + c2*e^(r2*t)
            let alpha = w0 * (zeta * zeta - 1.0).sqrt();
            let r1 = -zeta * w0 + alpha;
            let r2 = -zeta * w0 - alpha;
            let c1 = (v0 - r2 * x0) / (r1 - r2);
            let c2 = x0 - c1;
            let e1 = (r1 * t).exp();
            let e2 = (r2 * t).exp();
            let x = c1 * e1 + c2 * e2;
            let v = c1 * r1 * e1 + c2 * r2 * e2;
            (x, v)
        }
    }

    /// Peak displacement magnitude reached when entering the spring at `x0 = 0`
    /// with initial velocity `v0` (e.g. a momentum wall-hit).
    #[must_use]
    pub fn peak_excursion_from_velocity(self, v0: f64) -> f64 {
        let speed = v0.abs();
        let w0 = self.angular_frequency();
        let zeta = self.damping_ratio;
        if !speed.is_finite() || speed == 0.0 || w0 <= 0.0 || !zeta.is_finite() || zeta <= 0.0 {
            return 0.0;
        }
        let t_peak = if (zeta - 1.0).abs() < 1e-6 {
            1.0 / w0
        } else if zeta < 1.0 {
            let wd = w0 * (1.0 - zeta * zeta).sqrt();
            zeta.acos() / wd
        } else {
            let alpha = w0 * (zeta * zeta - 1.0).sqrt();
            let r1 = -zeta * w0 + alpha;
            let r2 = -zeta * w0 - alpha;
            (r2 / r1).ln() / (r1 - r2)
        };
        self.sample(0.0, speed, t_peak).0.abs()
    }

    /// Finite settling duration after which displacement stays within `pos_eps`
    /// and velocity stays within `vel_eps`.
    #[must_use]
    pub fn settling_duration(self, x0: f64, v0: f64, pos_eps: f64, vel_eps: f64) -> Duration {
        const MAX_SETTLE_SECS: f64 = 8.0;
        const STEP_SECS: f64 = 1.0 / 60.0;

        if !x0.is_finite() || !v0.is_finite() {
            return Duration::ZERO;
        }
        let pos_eps = pos_eps.max(1e-9);
        let vel_eps = vel_eps.max(1e-9);
        if x0.abs() <= pos_eps && v0.abs() <= vel_eps {
            return Duration::ZERO;
        }
        let w0 = self.angular_frequency();
        let zeta = self.damping_ratio;
        if w0 <= 0.0 || !zeta.is_finite() || zeta <= 0.0 {
            return Duration::ZERO;
        }

        // Slowest decay rate governs the envelope tail.
        let slow_rate = if zeta < 1.0 {
            zeta * w0
        } else if (zeta - 1.0).abs() < 1e-6 {
            w0
        } else {
            w0 * (zeta - (zeta * zeta - 1.0).sqrt())
        };
        // Peak scale of position and velocity envelopes so we can step until
        // the oscillator has decayed past both thresholds (including at least
        // half an oscillation check window for underdamped springs).
        let lookahead = if zeta < 1.0 {
            let wd = w0 * (1.0 - zeta * zeta).sqrt();
            (std::f64::consts::PI / wd).min(0.5)
        } else {
            0.0
        };
        let mut t = STEP_SECS;
        let max_t = if slow_rate > 0.0 { MAX_SETTLE_SECS.min(20.0 / slow_rate + lookahead) } else { MAX_SETTLE_SECS };
        while t < max_t {
            let (x, v) = self.sample(x0, v0, t);
            if x.abs() <= pos_eps && v.abs() <= vel_eps {
                // For underdamped springs, confirm it stays settled at the
                // next quarter- and half-period too so we don't stop on a zero
                // crossing with large velocity (already guarded by vel_eps) or
                // a peak just barely below eps.
                if lookahead == 0.0
                    || (self.sample(x0, v0, t + lookahead * 0.5).0.abs() <= pos_eps
                        && self.sample(x0, v0, t + lookahead).0.abs() <= pos_eps)
                {
                    return Duration::from_secs_f64(t);
                }
            }
            t += STEP_SECS;
        }
        Duration::from_secs_f64(max_t.max(STEP_SECS))
    }
}

/// Signed invertible rubber-band resistance:
/// `y(x) = sign(x) * (|x| * d * c) / (d + c * |x|)`.
///
/// Maps any finite raw pull `pull` past a resting limit into `(-d, d)` with
/// initial slope `c` at `0` and asymptotic cap `d = max_overscroll`. Returns
/// `0.0` when elasticity is disabled (`max_overscroll <= 0` or `resistance <= 0`).
#[must_use]
pub fn rubber_band(pull: f64, max_overscroll: f64, resistance: f64) -> f64 {
    if !pull.is_finite()
        || !max_overscroll.is_finite()
        || !resistance.is_finite()
        || max_overscroll <= 0.0
        || resistance <= 0.0
        || pull == 0.0
    {
        return 0.0;
    }
    let x = pull.abs();
    let d = max_overscroll;
    let c = resistance.min(1.0);
    let y = (x * d * c) / (d + c * x);
    y.copysign(pull)
}

/// Exact signed inverse of [`rubber_band`]:
/// `x(u) = sign(u) * (|u| * d) / (c * (d - |u|))`.
///
/// Used when grabbing an overscrolled camera mid-bounce so gesture tracking
/// resumes from `u` with zero jump. Clamps `|displayed|` slightly inside
/// `max_overscroll` so it always returns a finite pull.
#[must_use]
pub fn rubber_band_inv(displayed: f64, max_overscroll: f64, resistance: f64) -> f64 {
    if !displayed.is_finite()
        || !max_overscroll.is_finite()
        || !resistance.is_finite()
        || max_overscroll <= 0.0
        || resistance <= 0.0
        || displayed == 0.0
    {
        return 0.0;
    }
    let d = max_overscroll;
    let c = resistance.min(1.0);
    // Keep strictly below the asymptote `d` so the inverse stays finite.
    let u = displayed.abs().min(d * (1.0 - 1e-6));
    let x = (u * d) / (c * (d - u));
    x.copysign(displayed)
}

#[cfg(test)]
mod tests {
    use approx::assert_abs_diff_eq;

    use super::*;

    #[test]
    fn spring_boundary_conditions_and_damping_regimes() {
        for damping in [0.5, 1.0, 1.8] {
            let spring = Spring { response: Duration::from_millis(320), damping_ratio: damping };
            spring.validate().unwrap();

            // Exact initial state at t = 0.
            let (x0, v0) = spring.sample(1.5, -2.0, 0.0);
            assert_abs_diff_eq!(x0, 1.5, epsilon = 1e-12);
            assert_abs_diff_eq!(v0, -2.0, epsilon = 1e-12);

            // Velocity matches finite-difference derivative of displacement.
            let dt = 1e-6;
            let (x_a, v_mid) = spring.sample(1.5, 3.0, 0.08);
            let (x_b, _) = spring.sample(1.5, 3.0, 0.08 + dt);
            let (x_c, _) = spring.sample(1.5, 3.0, 0.08 - dt);
            assert_abs_diff_eq!(v_mid, (x_b - x_c) / (2.0 * dt), epsilon = 1e-4);
            let _ = x_a;

            // Settles cleanly within settling_duration.
            let settle = spring.settling_duration(1.5, 3.0, 1e-3, 1e-2);
            assert!(settle > Duration::ZERO && settle <= Duration::from_secs(8));
            let (x_end, v_end) = spring.sample(1.5, 3.0, settle.as_secs_f64());
            assert!(x_end.abs() <= 1e-3 + 1e-9, "damping={damping}: x_end={x_end}");
            assert!(v_end.abs() <= 1e-2 + 1e-9, "damping={damping}: v_end={v_end}");
        }

        // Critically damped spring from stationary release never overshoots zero.
        let critical = Spring::DEFAULT;
        for step in 1..=100 {
            let t = f64::from(step) * 0.01;
            let (x, _) = critical.sample(1.0, 0.0, t);
            assert!(x >= -1e-12, "critically damped spring overshot at t={t}: x={x}");
        }

        // Underdamped spring from stationary release crosses zero.
        let under = Spring { response: Duration::from_millis(320), damping_ratio: 0.4 };
        let min_x = (1..=100).map(|s| under.sample(1.0, 0.0, f64::from(s) * 0.005).0).fold(f64::INFINITY, f64::min);
        assert!(min_x < -0.1, "expected underdamped overshoot, got min_x={min_x}");
    }

    #[test]
    fn spring_peak_excursion_matches_sampled_maximum() {
        for damping in [0.6, 1.0, 1.5] {
            let spring = Spring { response: Duration::from_millis(300), damping_ratio: damping };
            let peak = spring.peak_excursion_from_velocity(10.0);
            let sampled =
                (1..=1000).map(|s| spring.sample(0.0, 10.0, f64::from(s) * 0.001).0.abs()).fold(0.0_f64, f64::max);
            assert_abs_diff_eq!(peak, sampled, epsilon = 1e-3);
        }
    }

    #[test]
    fn rubber_band_is_monotonic_bounded_and_exactly_invertible() {
        let d = 0.75;
        let c = 0.55;
        assert_eq!(rubber_band(0.0, d, c), 0.0);
        assert_eq!(rubber_band_inv(0.0, d, c), 0.0);

        // Slope near 0 equals resistance `c`.
        let eps = 1e-6;
        assert_abs_diff_eq!(rubber_band(eps, d, c) / eps, c, epsilon = 1e-4);

        // Strictly bounded below `d` even for huge pulls, and exact round-trip
        // for both positive and negative pulls.
        for pull in [-20.0, -3.0, -0.5, -0.05, 0.05, 0.5, 3.0, 20.0] {
            let displayed = rubber_band(pull, d, c);
            assert!(displayed.abs() < d);
            assert_eq!(displayed.signum(), pull.signum());
            let recovered = rubber_band_inv(displayed, d, c);
            assert_abs_diff_eq!(recovered, pull, epsilon = 1e-9);
        }

        // Disabled axis returns 0.
        assert_eq!(rubber_band(5.0, 0.0, c), 0.0);
        assert_eq!(rubber_band_inv(0.5, 0.0, c), 0.0);
    }

    #[test]
    fn spring_validation_rejects_non_positive_or_non_finite() {
        assert!(Spring { response: Duration::ZERO, damping_ratio: 1.0 }.validate().is_err());
        assert!(Spring { response: Duration::from_millis(300), damping_ratio: 0.0 }.validate().is_err());
        assert!(Spring { response: Duration::from_millis(300), damping_ratio: -0.5 }.validate().is_err());
        assert!(Spring { response: Duration::from_millis(300), damping_ratio: f64::NAN }.validate().is_err());
    }
}

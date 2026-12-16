use crate::interpolate::interpolation_factor;
use crate::range::Range;
use crate::unitbezier::UnitBezier;

#[derive(Clone, Copy, Debug, PartialEq, mln_wire::Wire)]
pub struct ExponentialInterpolator {
    pub(crate) base: f64,
}

impl ExponentialInterpolator {
    #[must_use]
    pub(crate) fn new(base: f64) -> Self {
        ExponentialInterpolator { base }
    }

    #[must_use]
    pub(crate) fn interpolation_factor(self, input_levels: Range<f64>, input: f64) -> f64 {
        interpolation_factor(self.base, input_levels, input)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CubicBezierInterpolator {
    pub(crate) bezier: UnitBezier,
    /// The control points as given, for serialization. Recomputing them from
    /// `bezier`'s polynomial coefficients has rounding errors (0.1 comes back as
    /// 0.10000000000000002, 1 as 1.0000000000000002), so the serialized
    /// expression might not parse back ("values between 0 and 1") or might
    /// parse to another curve.
    control_points: [f64; 4],
}

impl mln_wire::Wire for CubicBezierInterpolator {
    fn write(&self, w: &mut mln_wire::Writer<'_>) {
        self.control_points.write(w);
    }

    fn read(r: &mut mln_wire::Reader<'_>) -> Option<Self> {
        let [x1, y1, x2, y2] = <[f64; 4]>::read(r)?;
        Self::try_new(x1, y1, x2, y2).or_else(|| r.fail("invalid cubic Bézier control points"))
    }
}

impl From<CubicBezierInterpolator> for [f64; 4] {
    fn from(interpolator: CubicBezierInterpolator) -> Self {
        interpolator.control_points
    }
}

impl CubicBezierInterpolator {
    /// Linear curve from `(0, 0)` to `(1, 1)`.
    pub const LINEAR: Self = Self::new(0.0, 0.0, 1.0, 1.0);
    /// Symmetric ease-in-out curve `(0.42, 0.0, 0.58, 1.0)`.
    pub const EASE_IN_OUT: Self = Self::new(0.42, 0.0, 0.58, 1.0);

    /// The curve through the control points (x1, y1, x2, y2), or `None`
    /// unless every point is finite and x1 and x2 are within [0, 1].
    #[must_use]
    pub fn try_new(x1: f64, y1: f64, x2: f64, y2: f64) -> Option<Self> {
        let finite = [x1, y1, x2, y2].iter().all(|value| value.is_finite());
        (finite && (0.0..=1.0).contains(&x1) && (0.0..=1.0).contains(&x2))
            .then(|| CubicBezierInterpolator::new(x1, y1, x2, y2))
    }

    #[must_use]
    pub(crate) const fn new(x1: f64, y1: f64, x2: f64, y2: f64) -> Self {
        CubicBezierInterpolator { bezier: UnitBezier::new(x1, y1, x2, y2), control_points: [x1, y1, x2, y2] }
    }

    /// The control points `(x1, y1, x2, y2)` as given.
    #[must_use]
    pub const fn control_points(&self) -> [f64; 4] {
        self.control_points
    }

    /// Evaluates the curve at `x` in `[0, 1]`.
    #[must_use]
    pub fn solve(&self, x: f64) -> f64 {
        self.bezier.solve(x, 1e-6)
    }

    #[must_use]
    pub(crate) fn interpolation_factor(&self, input_levels: Range<f64>, input: f64) -> f64 {
        self.bezier.solve(interpolation_factor(1.0, input_levels, input), 1e-6)
    }
}

/// How an `interpolate` expression eases between its stops.
#[derive(Clone, Copy, Debug, PartialEq, mln_wire::Wire)]
pub enum Interpolator {
    Exponential(ExponentialInterpolator),
    CubicBezier(CubicBezierInterpolator),
}

impl Interpolator {
    #[must_use]
    pub(crate) fn interpolation_factor(&self, input_levels: Range<f64>, input: f64) -> f64 {
        match self {
            Interpolator::Exponential(i) => i.interpolation_factor(input_levels, input),
            Interpolator::CubicBezier(i) => i.interpolation_factor(input_levels, input),
        }
    }
}

impl From<ExponentialInterpolator> for Interpolator {
    fn from(i: ExponentialInterpolator) -> Self {
        Interpolator::Exponential(i)
    }
}

impl From<CubicBezierInterpolator> for Interpolator {
    fn from(i: CubicBezierInterpolator) -> Self {
        Interpolator::CubicBezier(i)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cubic_bezier_needs_finite_points_and_x_within_zero_and_one() {
        assert!(CubicBezierInterpolator::try_new(0.0, -0.5, 1.0, 1.5).is_some());
        for [x1, y1, x2, y2] in
            [[-0.1, 0.0, 0.5, 1.0], [0.0, 0.0, 1.1, 1.0], [f64::NAN, 0.0, 0.5, 1.0], [0.0, f64::INFINITY, 0.5, 1.0]]
        {
            assert!(CubicBezierInterpolator::try_new(x1, y1, x2, y2).is_none(), "{:?}", [x1, y1, x2, y2]);
        }
    }

    #[test]
    fn invalid_cubic_bezier_control_points_fail_to_decode() {
        let encoded = mln_wire::to_vec(&[2.0, 0.0, 0.5, 1.0]).unwrap();
        assert!(mln_wire::from_slice::<CubicBezierInterpolator>(&encoded).is_err());
    }
}

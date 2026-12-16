use std::marker::PhantomData;

use mln_style::color::Color;
use mln_style::types::Rotation;

/// A paint value whose range a binder can track.
pub trait StatisticValue {
    /// The number itself for `f32`, the length for a translation, and
    /// `None` for types without statistics.
    fn statistic(&self) -> Option<f32>;
}

impl StatisticValue for f32 {
    fn statistic(&self) -> Option<f32> {
        Some(*self)
    }
}

impl StatisticValue for Color {
    fn statistic(&self) -> Option<f32> {
        None
    }
}

impl StatisticValue for [f32; 2] {
    fn statistic(&self) -> Option<f32> {
        Some(self[0].hypot(self[1]))
    }
}

impl StatisticValue for Rotation {
    fn statistic(&self) -> Option<f32> {
        None
    }
}

impl StatisticValue for bool {
    fn statistic(&self) -> Option<f32> {
        None
    }
}

#[derive(Clone, Debug, mln_wire::Wire)]
pub struct PaintPropertyStatistics<T> {
    min: Option<f32>,
    max: Option<f32>,
    #[wire(skip)]
    _t: PhantomData<T>,
}

impl<T> Default for PaintPropertyStatistics<T> {
    fn default() -> Self {
        PaintPropertyStatistics { min: None, max: None, _t: PhantomData }
    }
}

impl<T: StatisticValue> PaintPropertyStatistics<T> {
    /// The smallest value added, as measured by [`StatisticValue::statistic`].
    #[must_use]
    pub fn min(&self) -> Option<f32> {
        self.min
    }

    /// The largest value added, as measured by [`StatisticValue::statistic`].
    #[must_use]
    pub fn max(&self) -> Option<f32> {
        self.max
    }

    /// Extends the range to include `value`.
    pub(crate) fn add(&mut self, value: &T) {
        if let Some(value) = value.statistic()
            && !value.is_nan()
        {
            self.min = Some(match self.min {
                Some(min) if min <= value => min,
                _ => value,
            });
            self.max = Some(match self.max {
                Some(max) if max >= value => max,
                _ => value,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::PaintPropertyStatistics;

    #[test]
    fn tracks_min_and_max_ignoring_nan() {
        let mut stats = PaintPropertyStatistics::<f32>::default();
        assert_eq!(stats.min(), None);
        assert_eq!(stats.max(), None);

        stats.add(&f32::NAN);
        assert_eq!(stats.min(), None);
        assert_eq!(stats.max(), None);

        stats.add(&-5.0);
        stats.add(&20.0);
        stats.add(&-30.0);
        stats.add(&f32::NAN);
        assert_eq!(stats.min(), Some(-30.0));
        assert_eq!(stats.max(), Some(20.0));
    }
}

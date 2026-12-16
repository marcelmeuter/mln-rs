/// We can choose to constrain the map both horizontally or vertically, only
/// vertically e.g. while panning, or screen to the specified bounds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u32)]
pub enum ConstrainMode {
    None,
    #[default]
    HeightOnly,
    WidthAndHeight,
    Screen,
}

/// How pan, fling, and anchored zoom gestures move the camera on a globe.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u32)]
pub enum GlobePanMode {
    /// Holds the camera's bearing fixed while panning and zooming, stopping at
    /// the poles.
    #[default]
    Turntable = 0,
    /// Turns the planet freely in 3D like a trackball: drags and anchored zooms
    /// turn the bearing with the planet and can carry the camera over a pole.
    /// Falls back to [`Turntable`](Self::Turntable) when the map's
    /// [`BearingLimit`](crate::camera::BearingLimit) locks the bearing at the
    /// current zoom.
    Trackball = 1,
}

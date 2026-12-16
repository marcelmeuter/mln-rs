use glam::DVec2;

/// How the camera projects the 3D scene onto the screen.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum CameraProjection {
    /// Standard perspective projection: farther geometry shrinks toward a
    /// vanishing point according to [`Camera::fov`](crate::camera::Camera::fov).
    #[default]
    Perspective,
    /// Oblique parallel height projection: height does not participate in the
    /// perspective divide and instead shifts points by `height_offset` screen
    /// pixels per pixel of height at the camera's center, with x right and y
    /// down (so `(0.0, -1.0)` draws heights straight up). Applies to the
    /// planar part of the view; spherical globe rendering always uses
    /// perspective.
    Oblique { height_offset: DVec2 },
}

impl CameraProjection {
    /// Oblique projection with height offset `(x, y)` screen pixels per pixel
    /// of height at camera center (x right, y down).
    #[must_use]
    pub const fn oblique(x: f64, y: f64) -> Self {
        CameraProjection::Oblique { height_offset: DVec2::new(x, y) }
    }

    /// Whether this projection uses oblique parallel height extrusion.
    #[must_use]
    pub const fn is_oblique(self) -> bool {
        matches!(self, CameraProjection::Oblique { .. })
    }

    /// Whether every numeric parameter of this projection is finite.
    #[must_use]
    pub fn is_finite(self) -> bool {
        match self {
            CameraProjection::Perspective => true,
            CameraProjection::Oblique { height_offset } => height_offset.x.is_finite() && height_offset.y.is_finite(),
        }
    }
}

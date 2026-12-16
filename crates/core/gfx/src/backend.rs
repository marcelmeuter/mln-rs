// The backends the library builds, which a host picks a device of. The
// renderer reads what it needs of one from its `Gpu`'s `Caps`.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Type {
    OpenGL,
    Metal,
    Vulkan,
    WebGPU,
    D3D12,
}

/// Which of several GPUs a library device renders on when the host names
/// none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PowerPreference {
    /// The backend's usual GPU.
    #[default]
    Default,
    /// The GPU that draws the least power, such as an integrated one: for a
    /// host on a battery, or one that would rather not run hot.
    LowPower,
    /// The fastest GPU, such as a discrete one.
    HighPerformance,
}

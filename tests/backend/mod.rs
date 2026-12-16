// Integration tests of `mln-rs` that exercise GPU-backend-specific behavior
// (shared render targets, target resize reallocation, and pixel-ratio/shader
// lifetime). CI's backend jobs (`.config/nextest.toml`'s `backend` profile
// and `tools/ci/backend-filter.sh`) select only this module from
// `mln-rs::integration`.

// Maps whose scale factor changes.
mod pixel_ratio;
// Maps whose size changes.
mod resize;
// Shared targets through an extension of the tests' own.
mod shared_targets;

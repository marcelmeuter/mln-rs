// Runs the suites with the manifest for the OS and backend, with the HTML
// report and each test's images in <name> in the test output directory
// (render_test::test_output_dir).
//
// The Metal backend draws a few tests differently (ignores/metal.json), and
// D3D12's WARP, CI's software rasterizer on Windows, a few more
// (ignores/d3d12.json). OpenGL's manifests allow a few
// tests more pixels than the others (allowed-opengl.json). Android's OpenGL
// manifest adds what the emulator's SwiftShader draws differently
// (ignores/no-anisotropy.json, allowed-swiftshader.json), OpenHarmony's
// what the emulator's Mesa llvmpipe draws differently (ignores/no-anisotropy.json,
// ignores/ohos-llvmpipe.json, allowed-ohos-llvmpipe.json), and iOS's Metal
// manifest what the iOS simulator can't draw (ignores/ios.json). The Vulkan
// backend on macOS runs on MoltenVK, whose manifest on CI (where `CI` is set)
// leaves out what it fails to draw on CI's virtual machines
// (ignores/moltenvk.json); a Mac's own GPU draws it all, with WebGPU's.
//
// The tests run in worker processes of the package's render-test binary
// (`--jobs`, src/jobs.rs): one per CPU, or $MLN_RENDER_TEST_JOBS (1: in the
// test's process), which the target environments whose devices run a test
// from a copy of its package set to 1, since the copy lacks that binary.

use std::path::PathBuf;

use render_test::test_map::MapFactory;
use render_test::{Arguments, RunResult};

/// The manifest for the OS and the backend that `MLN_RENDER_BACKEND` names,
/// and for Vulkan on macOS whether it runs on CI.
pub(crate) fn manifest() -> PathBuf {
    let name = match std::env::var("MLN_RENDER_BACKEND").map(|backend| backend.to_ascii_lowercase()).as_deref() {
        Ok("metal") if cfg!(target_os = "ios") => "ios-metal",
        Ok("metal") => "macos-metal",
        Ok("gl" | "gl-desktop") if cfg!(target_env = "ohos") => "ohos-opengl",
        Ok("gl" | "gl-desktop") if cfg!(target_os = "android") => "android-opengl",
        Ok("gl" | "gl-desktop") => "linux-opengl",
        Ok("vulkan") if cfg!(target_vendor = "apple") && std::env::var_os("CI").is_some() => "macos-vulkan",
        _ if cfg!(target_vendor = "apple") => "macos-wgpu",
        Ok("vulkan") if cfg!(target_os = "android") => "android-vulkan",
        Ok("vulkan") => "linux-vulkan",
        Ok("d3d12") => "windows-d3d12",
        _ => "linux-wgpu",
    };
    render_test::package_dir(env!("CARGO_MANIFEST_DIR")).join(format!("manifests/{name}.json"))
}

/// The arguments of a run of the suites named `name`.
pub(crate) fn arguments(name: &str) -> Arguments {
    let output = render_test::test_output_dir(env!("CARGO_TARGET_TMPDIR")).join(name);
    let mut arguments = Arguments::new(manifest(), output);
    arguments.jobs = std::env::var("MLN_RENDER_TEST_JOBS").map_or(0, |jobs| jobs.parse().expect("a number of jobs"));
    arguments.worker_program = Some(PathBuf::from(env!("CARGO_BIN_EXE_render-test")));
    arguments
}

pub(crate) fn run(arguments: &Arguments, factory: Option<MapFactory>) -> RunResult {
    render_test::run(arguments, factory).unwrap()
}

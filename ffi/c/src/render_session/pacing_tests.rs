//! `mln_map_set_frame_pacing()`: its options and its map, that null options
//! stop a pacer that the test refreshes, and on the platforms with a display
//! to follow, the frames it demands. The runtime's tests cover how a pacer
//! demands frames, and `mln_runtime::frame_pacer`'s each platform's source.

use core::ffi::c_void;
use std::sync::{OnceLock, mpsc};
use std::time::Duration;

use ::mln_runtime::frame_pacer::{VsyncSource, Vsyncs};

use super::tests::{attach_options, demand, frame_wakes, offscreen_target, rendered_map, sized, wait_for_frame_wake};
use super::*;
use crate::generated::types::{
    MLN_STATUS_INVALID_ARGUMENT, MLN_STATUS_INVALID_STATE, MLN_STATUS_UNSUPPORTED, mln_completion_result, mln_runtime,
};
use crate::map::mln_map_set_style;
use crate::map::tests::{create_map, options, release_map, style_text};
use crate::render_target::mln_map_attach_target;
use crate::runtime::tests::{Waiter, channel_completion, create as create_runtime, release as release_runtime};

const NO_DIAGNOSTIC: *mut mln_diagnostic = core::ptr::null_mut();

fn set_pacing(map: mln_map, options: Option<&mln_frame_pacing_options>) -> mln_status {
    let options = options.map_or(core::ptr::null(), core::ptr::from_ref);
    // SAFETY: the caller's options, and a null diagnostic.
    unsafe { mln_map_set_frame_pacing(map, options, NO_DIAGNOSTIC) }
}

fn pacing(fields: u32, maximum_frames_per_second: u32, view: *mut c_void) -> mln_frame_pacing_options {
    mln_frame_pacing_options { fields, maximum_frames_per_second, view, ..sized() }
}

fn barrier(map: mln_map) {
    let done = Waiter::new();
    // SAFETY: a local completion.
    let status = unsafe { mln_map_render_barrier(map, &raw const done.descriptor, NO_DIAGNOSTIC) };
    assert_eq!((status, done.status()), (MLN_STATUS_OK, MLN_STATUS_OK));
}

/// The frame results that wait.
fn drain(map: mln_map) -> Vec<mln_render_frame_result> {
    let mut batch = handles::NULL;
    let mut view = sized::<mln_render_frame_batch_view>();
    // SAFETY: local outputs.
    let status = unsafe { mln_map_drain_frame_results(map, &raw mut batch, &raw mut view, NO_DIAGNOSTIC) };
    assert_eq!(status, MLN_STATUS_OK);
    if batch == handles::NULL {
        return Vec::new();
    }
    // SAFETY: the batch's results, live until its disposal.
    let results = unsafe { core::slice::from_raw_parts(view.results, view.result_count) }.to_vec();
    crate::base::tests::dispose(batch);
    results
}

/// A map that rendered, with what it had to draw answered, and no frame result
/// waiting.
fn settled_map() -> (mln_runtime, mln_map) {
    let (runtime, map) = rendered_map();
    // The redraw that the new target asks for comes before the barrier, so the
    // demand after answers it.
    barrier(map);
    assert_eq!(demand(map, 0, 9), MLN_STATUS_OK);
    barrier(map);
    assert_eq!(drain(map).iter().map(|result| result.token).collect::<Vec<_>>(), [9]);
    (runtime, map)
}

fn end(runtime: mln_runtime, map: mln_map) {
    release_map(map);
    release_runtime(runtime);
}

#[test]
fn options_check_their_fields_limit_and_view() {
    let (runtime, map) = settled_map();
    let invalid = [
        pacing(MLN_FRAME_PACING_OPTION_MAXIMUM_FRAMES_PER_SECOND, 0, core::ptr::null_mut()),
        pacing(1 << 7, 30, core::ptr::null_mut()),
        pacing(MLN_FRAME_PACING_OPTION_VIEW, 0, core::ptr::null_mut()),
        mln_frame_pacing_options { size: 4, ..pacing(0, 0, core::ptr::null_mut()) },
    ];
    for options in invalid {
        assert_eq!(set_pacing(map, Some(&options)), MLN_STATUS_INVALID_ARGUMENT);
    }
    // A limit that its field doesn't set is no limit.
    let unset = pacing(0, 0, core::ptr::null_mut());
    let expected = if cfg!(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "tvos",
        target_os = "android",
        target_env = "ohos"
    )) {
        MLN_STATUS_OK
    } else {
        MLN_STATUS_UNSUPPORTED
    };
    assert_eq!(set_pacing(map, Some(&unset)), expected);
    end(runtime, map);
}

/// Only macOS, iOS and tvOS take a view, and only on the main thread, which
/// the tests don't run on.
#[test]
fn a_view_needs_an_apple_platform_and_its_main_thread() {
    let (runtime, map) = settled_map();
    let mut view = 0_u8;
    let options = pacing(MLN_FRAME_PACING_OPTION_VIEW, 0, (&raw mut view).cast());
    let apple = cfg!(any(target_os = "macos", target_os = "ios", target_os = "tvos"));
    let expected = if apple { MLN_STATUS_INVALID_STATE } else { MLN_STATUS_UNSUPPORTED };
    assert_eq!(set_pacing(map, Some(&options)), expected);
    end(runtime, map);
}

unsafe extern "C" fn ignore_redraw(_user_data: *mut c_void) {}

#[test]
fn set_frame_pacing_checks_its_map() {
    let (runtime, map) = settled_map();
    // Null options stop pacing, which a map that isn't paced takes too.
    assert_eq!(set_pacing(map, None), MLN_STATUS_OK);
    assert_eq!(set_pacing(handles::NULL, None), MLN_STATUS_INVALID_ARGUMENT);
    end(runtime, map);
    assert_eq!(set_pacing(map, None), MLN_STATUS_INVALID_STATE);

    let runtime = create_runtime();
    let map = create_map(runtime, &options(1.0));
    let target = offscreen_target(16, 16);
    let mut options = attach_options();
    options.redraw_wake.callback = Some(ignore_redraw);
    let attached = Waiter::new();
    // SAFETY: local arguments.
    let status = unsafe {
        mln_map_attach_target(
            map,
            &raw const target,
            0,
            &raw const options,
            &raw const attached.descriptor,
            NO_DIAGNOSTIC,
        )
    };
    assert_eq!((status, attached.status()), (MLN_STATUS_OK, MLN_STATUS_OK));
    // A target with a redraw wake takes no pacing, nor its removal.
    assert_eq!(set_pacing(map, None), MLN_STATUS_INVALID_STATE);
    end(runtime, map);
}

// MARK: - Paced frames

unsafe extern "C" fn send_update_generation(user_data: *mut c_void, result: *const mln_completion_result) {
    // SAFETY: the sender that `channel_completion` boxed, and the library's
    // result.
    unsafe {
        let sender = &*user_data.cast::<mpsc::Sender<(mln_status, u64)>>();
        let _ = sender.send(((*result).status, (*result).render_update_generation));
    }
}

/// Gives `map` a background of `color`, and returns the map update
/// generation of the frames that show it.
fn paint(map: mln_map, color: &str) -> u64 {
    let style = format!(
        r#"{{"version":8,"sources":{{}},"layers":[{{"id":"bg","type":"background","paint":{{"background-color":"{color}"}}}}]}}"#
    );
    let (completion, receiver) = channel_completion::<(mln_status, u64)>(send_update_generation);
    // SAFETY: local arguments, and a completion whose sender the library
    // releases after its call.
    let status = unsafe { mln_map_set_style(map, &style_text(&style), &raw const completion, NO_DIAGNOSTIC) };
    assert_eq!(status, MLN_STATUS_OK);
    let (status, generation) = receiver.recv().unwrap();
    assert_eq!(status, MLN_STATUS_OK);
    generation
}

/// Waits for a frame that the pacing demanded and that shows the map update
/// `generation`, skipping the frames before it.
fn wait_for_paced_frame(map: mln_map, generation: u64) {
    loop {
        let seen = frame_wakes();
        for result in drain(map) {
            assert_eq!(result.token, PACED_TOKEN, "only the pacing demands frames");
            if result.disposition == MLN_RENDER_RESULT_RENDERED && result.map_update_generation >= generation {
                return;
            }
        }
        wait_for_frame_wake(seen);
    }
}

/// A display that the test refreshes: each refresh that its pacer schedules
/// arrives on `scheduled`, and `refresh` sends one.
struct FakeDisplay {
    vsyncs: Arc<OnceLock<Vsyncs>>,
    scheduled: mpsc::Receiver<()>,
    refreshes: u32,
}

struct FakeSource(mpsc::Sender<()>);

impl VsyncSource for FakeSource {
    fn schedule(&self) {
        let _ = self.0.send(());
    }
}

impl FakeDisplay {
    fn pacer() -> (Self, Arc<FramePacer>) {
        let (schedule, scheduled) = mpsc::channel();
        let vsyncs = Arc::new(OnceLock::new());
        let pacer = FramePacer::with_source(None, |sent, _| {
            let _ = vsyncs.set(sent);
            Ok::<_, Error>(FakeSource(schedule))
        })
        .unwrap();
        (Self { vsyncs, scheduled, refreshes: 0 }, pacer)
    }

    /// Reports a refresh, whether or not the pacer scheduled one.
    fn refresh(&mut self) {
        self.refreshes += 1;
        self.vsyncs.get().unwrap().vsync(Duration::from_millis(16) * self.refreshes);
    }
}

/// Null options stop a map's pacing: a refresh of the pacer it had demands
/// nothing.
#[test]
fn null_options_stop_pacing() {
    let (runtime, map) = settled_map();
    let (mut display, pacer) = FakeDisplay::pacer();
    map::resolve(map).unwrap().map.set_frame_pacer(Some(Arc::clone(&pacer))).unwrap();
    let generation = paint(map, "red");
    display.scheduled.recv().unwrap();
    display.refresh();
    wait_for_paced_frame(map, generation);

    assert_eq!(set_pacing(map, None), MLN_STATUS_OK);
    barrier(map);
    drain(map);
    // The map's redraw has reached the renderer by the barrier, so a pacer
    // that the map still followed would answer this refresh with a frame.
    // The test holds the pacer, so the refresh reaches it.
    paint(map, "green");
    barrier(map);
    display.refresh();
    barrier(map);
    assert!(drain(map).is_empty());
    end(runtime, map);
}

// MARK: - The display's frames

/// The platforms with a display to follow from any thread.
#[cfg(any(target_os = "macos", target_os = "ios", target_os = "tvos", target_os = "android", target_env = "ohos"))]
mod display {
    use super::*;

    /// The display paces a map, and a call that fails leaves its pacing.
    /// On Apple's platforms the test refreshes the display link in place of
    /// the display, which may sleep.
    #[test]
    fn the_display_paces_a_map() {
        for options in
            [None, Some(pacing(MLN_FRAME_PACING_OPTION_MAXIMUM_FRAMES_PER_SECOND, 30, core::ptr::null_mut()))]
        {
            let (runtime, map) = settled_map();
            let options = options.unwrap_or_else(|| pacing(0, 0, core::ptr::null_mut()));
            assert_eq!(set_pacing(map, Some(&options)), MLN_STATUS_OK);
            // The map had nothing new to draw, so the refreshes answer
            // the paints' schedules.
            barrier(map);
            let mut refreshes = Refreshes::new();
            refreshes.refresh_after(map, "red", Duration::from_secs(1));
            let invalid = pacing(MLN_FRAME_PACING_OPTION_MAXIMUM_FRAMES_PER_SECOND, 0, core::ptr::null_mut());
            assert_eq!(set_pacing(map, Some(&invalid)), MLN_STATUS_INVALID_ARGUMENT);
            refreshes.refresh_after(map, "blue", Duration::from_secs(2));
            end(runtime, map);
        }
    }

    /// The display's refreshes: on Apple's platforms the test's, in place
    /// of the display, which may sleep; elsewhere the display's own.
    struct Refreshes {
        #[cfg(any(target_os = "macos", target_os = "ios", target_os = "tvos"))]
        display: ::mln_runtime::testing::DisplayRefreshes,
    }

    impl Refreshes {
        fn new() -> Self {
            Refreshes {
                #[cfg(any(target_os = "macos", target_os = "ios", target_os = "tvos"))]
                display: ::mln_runtime::testing::DisplayRefreshes::new(),
            }
        }

        /// Paints the map `color`, and waits for the paced frame that shows
        /// it, refreshing the display at `time` once the map schedules a
        /// refresh.
        #[cfg_attr(
            not(any(target_os = "macos", target_os = "ios", target_os = "tvos")),
            expect(clippy::unused_self, reason = "only Apple's platforms refresh the display through the test")
        )]
        fn refresh_after(&mut self, map: mln_map, color: &str, time: Duration) {
            let generation = paint(map, color);
            #[cfg(any(target_os = "macos", target_os = "ios", target_os = "tvos"))]
            self.display.refresh_when_scheduled(time).unwrap();
            #[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "tvos")))]
            let _ = time;
            wait_for_paced_frame(map, generation);
        }
    }
}

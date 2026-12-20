#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod capture;
mod clipboard;
mod hotkey;
mod hub;
mod input;
mod selector;
mod tray;
mod updater;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use eframe::egui;
use longscreenshot::config::AppConfig;
use longscreenshot::preview::{
    compute_initial_window_rect, DebugTelemetry, LivePreviewApp, LivePreviewCallbacks,
    PreviewSharedState, PreviewStatus,
};
use longscreenshot::recording::{replay, save_png, FrameRecorder};
use longscreenshot::stitcher::{StitchEvent, StreamingStitcher};

use crate::capture::{Region, ScreenCapturer};
use crate::hub::{load_app_icon, HubApp, HubOutcome};
use crate::input::{ExitReason, KeyboardController};
use crate::selector::{select_region, CaptureVeil};

const CAPTURE_INTERVAL: Duration = Duration::from_millis(40); // ~25 fps
const PREVIEW_REDRAW_INTERVAL: Duration = Duration::from_millis(50); // 20 fps cap
const IDLE_HINT: &str = "Scroll the selected area at your own pace. Press Done or Esc when finished.";

fn enable_dpi_awareness() {
    #[cfg(windows)]
    unsafe {
        #[link(name = "shcore")]
        extern "system" {
            fn SetProcessDpiAwareness(value: i32) -> i32;
        }
        let _ = SetProcessDpiAwareness(2);
    }
}

fn screen_dimensions() -> (i32, i32) {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN,
        };
        (
            GetSystemMetrics(SM_CXSCREEN).max(800),
            GetSystemMetrics(SM_CYSCREEN).max(600),
        )
    }
    #[cfg(target_os = "linux")]
    {
        use x11rb::connection::Connection;
        if let Ok((conn, screen_num)) = x11rb::connect(None) {
            let s = &conn.setup().roots[screen_num];
            return (s.width_in_pixels as i32, s.height_in_pixels as i32);
        }
        (1920, 1080)
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        (1920, 1080)
    }
}

#[allow(clippy::too_many_arguments)]
fn publish_status(
    preview: &Arc<Mutex<PreviewSharedState>>,
    stitcher: &Arc<Mutex<Option<StreamingStitcher>>>,
    keyboard: &KeyboardController,
    capture_state: &str,
    last_result: &str,
    last_result_failed: bool,
    failure_hint: &str,
    recommendation: &str,
) {
    let (total_dimensions, successful_merges, can_undo) = {
        let guard = stitcher.lock().unwrap();
        if let Some(ref s) = *guard {
            (
                format!("{}x{}", s.width(), s.height()),
                s.merge_count,
                s.can_undo(),
            )
        } else {
            ("0x0".to_string(), 0, false)
        }
    };

    let status = PreviewStatus {
        capture_state: capture_state.to_string(),
        total_dimensions,
        successful_merges,
        can_undo,
        accepting_input: !keyboard.should_exit(),
        last_result: last_result.to_string(),
        last_result_failed,
        failure_hint: failure_hint.to_string(),
        recommendation: recommendation.to_string(),
    };
    preview.lock().unwrap().update_status(status);
}

fn run_replay(dir: PathBuf, tolerance: f64) -> Result<(), String> {
    let (stitcher, events) = replay(&dir, tolerance)?;
    let out_path = dir.join("stitched.png");
    let image = stitcher.to_image();
    save_png(&out_path, &image)?;
    eprintln!(
        "Replayed {} frames -> {} ({}x{})",
        events.len() + 1,
        out_path.display(),
        image.width,
        image.height
    );
    Ok(())
}

fn run_hub(cfg: AppConfig) -> Option<AppConfig> {
    let outcome = Arc::new(Mutex::new(HubOutcome::Quit));
    let (screen_w, screen_h) = screen_dimensions();
    let hub_w = 520.0_f32;
    let hub_h = 740.0_f32.min((screen_h as f32 - 60.0).max(520.0));
    let center_x = ((screen_w as f32 - hub_w) * 0.5).max(16.0);
    let center_y = ((screen_h as f32 - hub_h) * 0.5).max(16.0);

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("LongScreenshot")
        .with_position([center_x, center_y])
        .with_inner_size([hub_w, hub_h])
        .with_min_inner_size([440.0, 460.0])
        .with_resizable(true);
    if let Some(icon) = load_app_icon() {
        viewport = viewport.with_icon(Arc::new(icon));
    }

    let native_options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    let outcome_c = Arc::clone(&outcome);
    let _ = eframe::run_native(
        "LongScreenshot",
        native_options,
        Box::new(move |_cc| Ok(Box::new(HubApp::new(cfg, outcome_c)))),
    );

    let res = outcome.lock().unwrap().clone();
    match res {
        HubOutcome::StartCapture(c) => Some(c),
        HubOutcome::Quit => None,
    }
}

fn main() {
    let mut pargs = pico_args::Arguments::from_env();

    if pargs.contains(["-V", "--version"]) {
        println!("LongScreenshot {}", env!("CARGO_PKG_VERSION"));
        return;
    }

    if pargs.subcommand().ok().flatten().as_deref() == Some("replay") {
        let tolerance: f64 = pargs
            .opt_value_from_str("--tolerance")
            .ok()
            .flatten()
            .unwrap_or(20.0);
        let dir: PathBuf = match pargs.free_from_str() {
            Ok(d) => d,
            Err(_) => {
                eprintln!("Usage: longscreenshot replay <DIR> [--tolerance <FLOAT>]");
                std::process::exit(2);
            }
        };
        if let Err(e) = run_replay(dir, tolerance) {
            eprintln!("Replay failed: {e}");
            std::process::exit(1);
        }
        return;
    }

    let daemon_mode = pargs.contains("--daemon");
    let direct_capture = pargs.contains("--capture");
    let debug_mode = pargs.contains("--debug");
    let record_dir: Option<PathBuf> = pargs.opt_value_from_str("--record").ok().flatten();

    enable_dpi_awareness();
    updater::cleanup_old_binary();

    if daemon_mode {
        tray::run_daemon();
        return;
    }

    let portable = longscreenshot::config::is_portable_mode();
    let first_run = longscreenshot::config::config_file_path().is_some_and(|p| !p.exists());
    let mut cfg = AppConfig::load();
    if portable {
        if first_run {
            let _ = cfg.save();
        }
    } else if hotkey::is_msi_install() {
        if first_run {
            let _ = hotkey::set_autostart(cfg.start_on_login);
            let _ = cfg.save();
        }
    } else if first_run && !hotkey::is_installed() {
        let _ = hotkey::install_shortcut(&cfg.hotkey, cfg.start_on_login);
        let _ = cfg.save();
    } else if hotkey::is_installed() {
        hotkey::sync_shortcut_target(&cfg.hotkey);
    }
    if cfg.run_in_background {
        tray::ensure_daemon_running();
    }
    if !direct_capture && record_dir.is_none() {
        let Some(updated) = run_hub(cfg) else {
            return;
        };
        cfg = updated;
    }

    // Prevent overlapping capture overlays if the hotkey is pressed twice quickly
    let _capture_guard = if direct_capture {
        match tray::CaptureGuard::try_acquire() {
            Some(g) => Some(g),
            None => return,
        }
    } else {
        None
    };

    let Some(region) = select_region() else {
        return;
    };

    let recorder = record_dir.and_then(|dir| match FrameRecorder::new(&dir) {
        Ok(r) => Some(r),
        Err(e) => {
            eprintln!("Warning: could not start recorder: {e}");
            None
        }
    });

    let keyboard = KeyboardController::new();
    keyboard.start_escape_listener();

    let veil = Arc::new(CaptureVeil::show_around(region));
    if !cfg.dim_outside {
        veil.set_visible(false);
    }

    let stitcher_state: Arc<Mutex<Option<StreamingStitcher>>> = Arc::new(Mutex::new(None));
    let preview_state = Arc::new(Mutex::new(PreviewSharedState {
        tolerance: cfg.tolerance,
        keep_static_sides: cfg.keep_static_sides,
        veil_enabled: cfg.dim_outside,
        open_folder_after_done: cfg.open_folder_after_done,
        ..Default::default()
    }));

    // Spawn capture worker
    {
        let preview_c = Arc::clone(&preview_state);
        let stitcher_c = Arc::clone(&stitcher_state);
        let kb_c = keyboard.clone();
        let veil_c = Arc::clone(&veil);
        let cfg_c = cfg.clone();
        thread::spawn(move || {
            capture_loop(region, preview_c, stitcher_c, kb_c, recorder, veil_c, cfg_c);
        });
    }

    let (screen_w, screen_h) = screen_dimensions();
    let (init_x, init_y, init_w, init_h) = compute_initial_window_rect(
        region.left,
        region.top,
        region.width,
        screen_w,
        screen_h,
        debug_mode,
    );

    let callbacks = LivePreviewCallbacks {
        on_undo: {
            let s = Arc::clone(&stitcher_state);
            let p = Arc::clone(&preview_state);
            let k = keyboard.clone();
            Box::new(move || {
                let (restored, dims_label) = {
                    let mut guard = s.lock().unwrap();
                    let Some(ref mut st) = *guard else { return };
                    if !st.undo() {
                        return;
                    }
                    (
                        st.snapshot(),
                        format!("{} × {} px", st.width(), st.height()),
                    )
                };
                p.lock().unwrap().update_snapshot(restored, None);
                publish_status(
                    &p,
                    &s,
                    &k,
                    "ready",
                    &format!("Undid ({dims_label})"),
                    false,
                    "",
                    IDLE_HINT,
                );
            })
        },
        on_cancel: {
            let s = Arc::clone(&stitcher_state);
            let p = Arc::clone(&preview_state);
            let k = keyboard.clone();
            Box::new(move || {
                k.request_exit(ExitReason::Cancelled);
                publish_status(
                    &p,
                    &s,
                    &k,
                    "cancelled",
                    "Cancelling",
                    false,
                    "",
                    "Closing without copying the stitched image",
                );
            })
        },
        on_save_as: {
            let s = Arc::clone(&stitcher_state);
            let p = Arc::clone(&preview_state);
            let k = keyboard.clone();
            let v = Arc::clone(&veil);
            let save_dir = cfg.save_dir.clone();
            Box::new(move || {
                let img = {
                    let mut guard = s.lock().unwrap();
                    let Some(ref mut st) = *guard else { return };
                    st.flush_pending();
                    st.to_image()
                };
                let was_veil_enabled = p.lock().unwrap().veil_enabled;
                if was_veil_enabled {
                    v.set_visible(false);
                }
                let p_c = Arc::clone(&p);
                let s_c = Arc::clone(&s);
                let k_c = k.clone();
                let v_c = Arc::clone(&v);
                let dir_c = save_dir.clone();
                thread::spawn(move || {
                    let ts = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .map(|d| d.as_secs())
                        .unwrap_or(0);
                    let default_name = format!("LongScreenshot_{ts}.png");
                    if let Some(dest) = hotkey::pick_save_png_path(&dir_c, &default_name) {
                        match save_png(&dest, &img) {
                            Ok(()) => {
                                let open_after = p_c.lock().unwrap().open_folder_after_done;
                                if open_after {
                                    hotkey::reveal_file_in_explorer(&dest);
                                }
                                k_c.request_exit(ExitReason::Cancelled);
                                v_c.close();
                                p_c.lock().unwrap().request_close();
                            }
                            Err(e) => {
                                if was_veil_enabled && p_c.lock().unwrap().veil_enabled {
                                    v_c.set_visible(true);
                                    thread::sleep(Duration::from_millis(30));
                                    p_c.lock().unwrap().request_raise();
                                }
                                publish_status(
                                    &p_c,
                                    &s_c,
                                    &k_c,
                                    "capturing",
                                    "Save failed",
                                    true,
                                    &e,
                                    IDLE_HINT,
                                );
                            }
                        }
                    } else if was_veil_enabled && p_c.lock().unwrap().veil_enabled {
                        v_c.set_visible(true);
                        thread::sleep(Duration::from_millis(30));
                        p_c.lock().unwrap().request_raise();
                    }
                });
            })
        },
        on_copy: {
            let s = Arc::clone(&stitcher_state);
            let p = Arc::clone(&preview_state);
            let k = keyboard.clone();
            Box::new(move || {
                let img = {
                    let mut guard = s.lock().unwrap();
                    let Some(ref mut st) = *guard else { return };
                    st.flush_pending();
                    st.to_image()
                };
                match clipboard::copy_image_to_clipboard(&img) {
                    Ok(()) => publish_status(
                        &p,
                        &s,
                        &k,
                        "capturing",
                        "Copied to clipboard",
                        false,
                        "",
                        IDLE_HINT,
                    ),
                    Err(e) => publish_status(
                        &p,
                        &s,
                        &k,
                        "capturing",
                        "Copy failed",
                        true,
                        &e,
                        IDLE_HINT,
                    ),
                }
            })
        },
        on_done: {
            let s = Arc::clone(&stitcher_state);
            let p = Arc::clone(&preview_state);
            let k = keyboard.clone();
            Box::new(move || {
                k.request_exit(ExitReason::Done);
                publish_status(
                    &p,
                    &s,
                    &k,
                    "finishing",
                    "Finishing",
                    false,
                    "",
                    "Copying the stitched image to the clipboard",
                );
            })
        },
        on_veil_toggle: {
            let v = Arc::clone(&veil);
            let p = Arc::clone(&preview_state);
            Box::new(move |visible| {
                v.set_visible(visible);
                if visible {
                    let p_c = Arc::clone(&p);
                    thread::spawn(move || {
                        thread::sleep(Duration::from_millis(30));
                        p_c.lock().unwrap().request_raise();
                    });
                }
            })
        },
    };

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("LongScreenshot")
        .with_decorations(false)
        .with_always_on_top()
        .with_taskbar(false)
        .with_position([init_x, init_y])
        .with_inner_size([init_w, init_h])
        .with_min_inner_size([280.0, 340.0]);
    if let Some(icon) = load_app_icon() {
        viewport = viewport.with_icon(Arc::new(icon));
    }

    let native_options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    let preview_for_app = Arc::clone(&preview_state);
    let _ = eframe::run_native(
        "LongScreenshot",
        native_options,
        Box::new(move |_cc| {
            Ok(Box::new(LivePreviewApp::new(
                preview_for_app,
                callbacks,
                debug_mode,
            )))
        }),
    );

    keyboard.request_exit(ExitReason::Cancelled);
    veil.close();
}

fn capture_loop(
    region: Region,
    preview: Arc<Mutex<PreviewSharedState>>,
    stitcher_arc: Arc<Mutex<Option<StreamingStitcher>>>,
    keyboard: KeyboardController,
    mut recorder: Option<FrameRecorder>,
    veil: Arc<CaptureVeil>,
    cfg: AppConfig,
) {
    publish_status(
        &preview,
        &stitcher_arc,
        &keyboard,
        "initializing",
        "Preparing capture",
        false,
        "",
        "Wait for the preview to initialize",
    );

    let mut capturer = match ScreenCapturer::new(region) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("Screen capture init failed: {e}");
            veil.close();
            preview.lock().unwrap().request_close();
            return;
        }
    };

    let mut paused_for_overlap = false;
    let mut shown: Option<(usize, usize, usize, bool)> = None;
    let mut lost_shown = false;
    let mut last_preview_push = Instant::now() - PREVIEW_REDRAW_INTERVAL;
    let mut last_debug_info: Option<DebugTelemetry> = None;

    while !keyboard.should_exit() {
        let tick_start = Instant::now();

        let overlaps = preview
            .lock()
            .unwrap()
            .overlaps_rect(region.left, region.top, region.width, region.height);
        if overlaps {
            if !paused_for_overlap {
                paused_for_overlap = true;
                publish_status(
                    &preview,
                    &stitcher_arc,
                    &keyboard,
                    "paused",
                    "Preview overlaps capture area",
                    true,
                    "Move the preview window outside the capture box to resume",
                    "Move the preview window outside the capture box to resume",
                );
            }
            thread::sleep(Duration::from_millis(100));
            continue;
        }

        if paused_for_overlap {
            paused_for_overlap = false;
            publish_status(
                &preview,
                &stitcher_arc,
                &keyboard,
                "ready",
                "Capture resumed",
                false,
                "",
                IDLE_HINT,
            );
        }

        let Ok(frame) = capturer.grab() else {
            thread::sleep(CAPTURE_INTERVAL);
            continue;
        };
        if let Some(ref mut rec) = recorder {
            rec.add(&frame);
        }

        let is_first = stitcher_arc.lock().unwrap().is_none();
        if is_first {
            let initial_snap = {
                let mut guard = stitcher_arc.lock().unwrap();
                let st = StreamingStitcher::new(frame);
                let snap = st.snapshot();
                *guard = Some(st);
                snap
            };
            let dims = format!("{} × {} px", initial_snap.width, initial_snap.height);
            shown = Some((
                initial_snap.width,
                initial_snap.height,
                initial_snap.viewport_top,
                false,
            ));
            last_preview_push = Instant::now();
            preview.lock().unwrap().update_snapshot(initial_snap, None);
            publish_status(
                &preview,
                &stitcher_arc,
                &keyboard,
                "ready",
                &dims,
                false,
                "",
                IDLE_HINT,
            );
            thread::sleep(CAPTURE_INTERVAL);
            continue;
        }

        let (tolerance, keep_sides) = {
            let p = preview.lock().unwrap();
            (p.tolerance as f64, p.keep_static_sides)
        };

        let (outcome, current, redraw_snap, dims_label) = {
            let mut guard = stitcher_arc.lock().unwrap();
            let st = guard.as_mut().unwrap();
            st.keep_static_sides = keep_sides;
            let outcome = st.process_frame_with(frame, tolerance, 2);
            let current = (st.width(), st.height(), st.viewport_top(), st.lost);
            let redraw = Some(current) != shown
                && last_preview_push.elapsed() >= PREVIEW_REDRAW_INTERVAL;
            let snap = if redraw { Some(st.snapshot()) } else { None };
            let dims = format!("{} × {} px", st.width(), st.height());
            (outcome, current, snap, dims)
        };

        if outcome.height_added > 0 {
            last_debug_info = Some(DebugTelemetry {
                frame_ms: tick_start.elapsed().as_secs_f64() * 1000.0,
                static_top: outcome.static_top,
                static_bottom: outcome.static_bottom,
                score: outcome.score,
            });
        }
        if let Some(snap) = redraw_snap {
            preview
                .lock()
                .unwrap()
                .update_snapshot(snap, last_debug_info);
            shown = Some(current);
            last_preview_push = Instant::now();
        }

        let lost = current.3;
        if lost && !lost_shown {
            lost_shown = true;
            publish_status(
                &preview,
                &stitcher_arc,
                &keyboard,
                "lost overlap",
                "Scrolled too fast",
                true,
                "Scroll back to the red marker to reconnect",
                "Scroll back to the red marker to reconnect",
            );
        } else if !lost && (lost_shown || outcome.event == StitchEvent::Merged) {
            lost_shown = false;
            publish_status(
                &preview,
                &stitcher_arc,
                &keyboard,
                "capturing",
                &dims_label,
                false,
                "",
                IDLE_HINT,
            );
        }

        let elapsed = tick_start.elapsed();
        if elapsed < CAPTURE_INTERVAL {
            thread::sleep((CAPTURE_INTERVAL - elapsed).max(Duration::from_millis(5)));
        }
    }

    if let Some(rec) = recorder.take() {
        let _ = rec.close();
    }

    let mut final_image = None;
    let mut final_snapshot = None;
    if keyboard.exit_reason() != ExitReason::Cancelled {
        let mut guard = stitcher_arc.lock().unwrap();
        if let Some(ref mut st) = *guard {
            st.flush_pending();
            if st.merge_count > 0 || keyboard.exit_reason() == ExitReason::Done {
                final_image = Some(st.to_image());
                final_snapshot = Some(st.snapshot());
            }
        }
    }

    if let Some(img) = final_image {
        if let Some(snap) = final_snapshot {
            preview.lock().unwrap().update_snapshot(snap, None);
        }
        if cfg.copy_clipboard {
            if let Err(e) = clipboard::copy_image_to_clipboard(&img) {
                eprintln!("Clipboard copy failed: {e}");
            }
        }
        let open_after = preview.lock().unwrap().open_folder_after_done;
        let mut saved_path: Option<PathBuf> = None;
        if cfg.auto_save || open_after {
            if let Err(e) = std::fs::create_dir_all(&cfg.save_dir) {
                eprintln!("Could not create screenshots folder: {e}");
            } else {
                let ts = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                let out_path = cfg.save_dir.join(format!("LongScreenshot_{ts}.png"));
                match save_png(&out_path, &img) {
                    Ok(()) => saved_path = Some(out_path),
                    Err(e) => eprintln!("Auto-save failed: {e}"),
                }
            }
        }
        if open_after {
            if let Some(ref p) = saved_path {
                hotkey::reveal_file_in_explorer(p);
            } else {
                hotkey::open_folder(&cfg.save_dir);
            }
        }
        publish_status(
            &preview,
            &stitcher_arc,
            &keyboard,
            "completed",
            "Saved stitched image",
            false,
            "",
            "Done",
        );
    } else {
        let state_str = if keyboard.exit_reason() == ExitReason::Cancelled {
            "cancelled"
        } else {
            "stopped"
        };
        publish_status(
            &preview,
            &stitcher_arc,
            &keyboard,
            state_str,
            "Exited without saving stitched output",
            false,
            "",
            "Done",
        );
    }

    veil.close();
    preview.lock().unwrap().request_close();
}

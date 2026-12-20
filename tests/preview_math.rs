use longscreenshot::preview::{clamp_preview_zoom, compute_fit_scale, next_preview_zoom};

#[test]
fn fit_scale_shrinks_monotonically_as_stitched_image_grows() {
    let (slot_w, slot_h) = (320, 700);
    let s1 = compute_fit_scale(1000, 800, slot_w, slot_h, 1.0);
    let s2 = compute_fit_scale(1000, 2500, slot_w, slot_h, 1.0);
    let s3 = compute_fit_scale(1000, 10000, slot_w, slot_h, 1.0);
    let s4 = compute_fit_scale(1000, 30000, slot_w, slot_h, 1.0);

    assert!(s1 > s2 && s2 > s3 && s3 > s4 && s4 > 0.0);
    assert_eq!((30000.0 * s4).round() as usize, slot_h);
    assert!(((1000.0 * s4).round() as usize) < 30);
}

#[test]
fn fit_scale_caps_at_max_scale_for_small_regions() {
    assert_eq!(compute_fit_scale(200, 200, 400, 700, 1.0), 1.0);
}

#[test]
fn zoom_is_clamped_to_sane_bounds() {
    assert_eq!(clamp_preview_zoom(0.05, 0.25, 3.0), 0.25);
    assert_eq!(clamp_preview_zoom(5.0, 0.25, 3.0), 3.0);
}

#[test]
fn ctrl_wheel_steps_zoom_in_and_out() {
    assert!(next_preview_zoom(1.0, 120.0, 0.25, 3.0) > 1.0);
    assert!(next_preview_zoom(1.0, -120.0, 0.25, 3.0) < 1.0);
}

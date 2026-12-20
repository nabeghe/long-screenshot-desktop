use std::sync::{Arc, Mutex};

use eframe::egui::{self, Color32, ColorImage, CornerRadius, FontId, Pos2, Rect, Stroke, TextureFilter, TextureHandle, TextureOptions, Vec2};

use crate::stitcher::{ResampleMode, RgbFrame, StitchSnapshot};

pub const PAPER_RGB: [u8; 3] = [223, 232, 214];
pub const GRID_MAJOR_RGB: [u8; 3] = [159, 181, 154];
pub const GRID_MINOR_RGB: [u8; 3] = [200, 214, 192];

const PAPER: Color32 = Color32::from_rgb(223, 232, 214);
const GRID_MAJOR: Color32 = Color32::from_rgb(159, 181, 154);
const GRID_MINOR: Color32 = Color32::from_rgb(200, 214, 192);
const SCALE_INK: Color32 = Color32::from_rgb(43, 58, 57);
const HOUSING: Color32 = Color32::from_rgb(43, 52, 57);
const KEY_FACE: Color32 = Color32::from_rgb(47, 55, 62);
const KEY_EDGE: Color32 = Color32::from_rgb(86, 96, 107);
const KEY_GO: Color32 = Color32::from_rgb(25, 130, 72);
const HOUSING_TEXT: Color32 = Color32::from_rgb(236, 239, 234);
const HOUSING_MUTED: Color32 = Color32::from_rgb(150, 156, 150);
const PEN: Color32 = Color32::from_rgb(75, 45, 127);
const EVENT: Color32 = Color32::from_rgb(192, 57, 43);

const PAD: f32 = 8.0;
const GAP: f32 = 4.0;
const GRID_COLUMN: f32 = 10.0;
const MARGIN_GAP: f32 = 16.0;
const MARGIN_RIGHT: f32 = 24.0;
const MINIMAP_W: f32 = 64.0;
const LENS_GAP: f32 = 20.0;
const LABEL_SPACING: f64 = 48.0;
const GRIP: f32 = 14.0;
const SCALE_W: f32 = 58.0;
const MIN_WINDOW_W: f32 = 280.0;
const MIN_WINDOW_H: f32 = 340.0;

const SCALE_STEPS: [usize; 16] = [
    10, 20, 25, 50, 100, 200, 250, 500, 1000, 2000, 2500, 5000, 10000, 20000, 25000, 50000,
];

pub fn clamp_preview_zoom(value: f64, min_zoom: f64, max_zoom: f64) -> f64 {
    let rounded = (value * 1000.0).round() / 1000.0;
    rounded.clamp(min_zoom, max_zoom)
}

pub fn next_preview_zoom(
    current_zoom: f64,
    wheel_rotation: f64,
    min_zoom: f64,
    max_zoom: f64,
) -> f64 {
    let factor = if wheel_rotation > 0.0 {
        1.15
    } else {
        1.0 / 1.15
    };
    clamp_preview_zoom(current_zoom * factor, min_zoom, max_zoom)
}

/// Always fit the entire stitched image inside the minimap slot so growing height visibly shrinks it.
pub fn compute_fit_scale(
    image_width: usize,
    image_height: usize,
    slot_width: usize,
    slot_height: usize,
    max_scale: f64,
) -> f64 {
    let sx = slot_width as f64 / image_width.max(1) as f64;
    let sy = slot_height as f64 / image_height.max(1) as f64;
    max_scale.min(sx).min(sy)
}

pub fn scale_step(scale: f64) -> usize {
    for &step in &SCALE_STEPS {
        if step as f64 * scale >= LABEL_SPACING {
            return step;
        }
    }
    *SCALE_STEPS.last().unwrap()
}

fn format_thousands(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out.chars().rev().collect()
}

#[derive(Clone, Debug)]
pub struct PreviewStatus {
    pub capture_state: String,
    pub total_dimensions: String,
    pub successful_merges: usize,
    pub can_undo: bool,
    pub accepting_input: bool,
    pub last_result: String,
    pub last_result_failed: bool,
    pub failure_hint: String,
    pub recommendation: String,
}

impl Default for PreviewStatus {
    fn default() -> Self {
        Self {
            capture_state: "idle".to_string(),
            total_dimensions: "0x0".to_string(),
            successful_merges: 0,
            can_undo: false,
            accepting_input: true,
            last_result: String::new(),
            last_result_failed: false,
            failure_hint: String::new(),
            recommendation: String::new(),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct DebugTelemetry {
    pub frame_ms: f64,
    pub static_top: usize,
    pub static_bottom: usize,
    pub score: f64,
}

impl Default for DebugTelemetry {
    fn default() -> Self {
        Self {
            frame_ms: 0.0,
            static_top: 0,
            static_bottom: 0,
            score: 1.0,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct WindowRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

pub struct PreviewSharedState {
    pub snapshot: Option<StitchSnapshot>,
    pub snapshot_rev: u64,
    pub status: PreviewStatus,
    pub debug_info: DebugTelemetry,
    pub tolerance: i32,
    pub keep_static_sides: bool,
    pub veil_enabled: bool,
    pub open_folder_after_done: bool,
    pub raise_preview: bool,
    pub window_rect: WindowRect,
    pub should_close: bool,
    pub egui_ctx: Option<egui::Context>,
}

impl Default for PreviewSharedState {
    fn default() -> Self {
        Self {
            snapshot: None,
            snapshot_rev: 0,
            status: PreviewStatus::default(),
            debug_info: DebugTelemetry::default(),
            tolerance: 20,
            keep_static_sides: false,
            veil_enabled: true,
            open_folder_after_done: false,
            raise_preview: false,
            window_rect: WindowRect {
                x: 0,
                y: 0,
                width: 0,
                height: 0,
            },
            should_close: false,
            egui_ctx: None,
        }
    }
}

impl PreviewSharedState {
    pub fn update_snapshot(&mut self, snapshot: StitchSnapshot, debug: Option<DebugTelemetry>) {
        self.snapshot = Some(snapshot);
        self.snapshot_rev = self.snapshot_rev.wrapping_add(1);
        if let Some(d) = debug {
            self.debug_info = d;
        }
        if let Some(ctx) = &self.egui_ctx {
            ctx.request_repaint();
        }
    }

    pub fn update_status(&mut self, status: PreviewStatus) {
        self.status = status;
        if let Some(ctx) = &self.egui_ctx {
            ctx.request_repaint();
        }
    }

    pub fn request_close(&mut self) {
        self.should_close = true;
        if let Some(ctx) = &self.egui_ctx {
            ctx.request_repaint();
        }
    }

    pub fn request_raise(&mut self) {
        self.raise_preview = true;
        if let Some(ctx) = &self.egui_ctx {
            ctx.request_repaint();
        }
    }

    pub fn overlaps_rect(&self, left: i32, top: i32, width: i32, height: i32) -> bool {
        let r = self.window_rect;
        if r.width <= 0 || r.height <= 0 {
            return false;
        }
        !(r.x + r.width <= left
            || left + width <= r.x
            || r.y + r.height <= top
            || top + height <= r.y)
    }
}

pub fn compute_initial_window_rect(
    sel_left: i32,
    sel_top: i32,
    sel_width: i32,
    screen_w: i32,
    screen_h: i32,
    debug_mode: bool,
) -> (f32, f32, f32, f32) {
    let margin = 16.0_f32;
    let init_w = if debug_mode { 460.0 } else { 380.0 };
    let init_h = 800.0_f32.min((screen_h as f32 - margin * 2.0).max(MIN_WINDOW_H));
    let avail_right = (screen_w - (sel_left + sel_width)) as f32 - margin * 2.0;
    let avail_left = sel_left as f32 - margin * 2.0;

    let min_w = (sel_width as f32 * 0.35 + SCALE_W + MARGIN_GAP + MINIMAP_W + LENS_GAP + MARGIN_RIGHT)
        .max(MIN_WINDOW_W);
    let max_w = (sel_width as f32 * 0.60 + SCALE_W + MARGIN_GAP + MINIMAP_W + LENS_GAP + MARGIN_RIGHT)
        .max(init_w);

    let (pos_x, win_w) = if avail_right >= min_w || avail_left <= 0.0 {
        let w = max_w.min(avail_right).max(MIN_WINDOW_W).min(init_w.max(min_w));
        let x = (sel_left + sel_width) as f32 + margin;
        (x.min((screen_w as f32 - margin - w).max(margin)), w)
    } else {
        let w = max_w.min(avail_left).max(MIN_WINDOW_W).min(init_w.max(min_w));
        let x = sel_left as f32 - w - margin;
        (x.max(margin), w)
    };

    let pos_y = (sel_top as f32)
        .max(margin)
        .min((screen_h as f32 - margin - init_h).max(margin));
    (pos_x, pos_y, win_w, init_h)
}

pub struct LivePreviewCallbacks {
    pub on_undo: Box<dyn Fn() + Send + Sync>,
    pub on_cancel: Box<dyn Fn() + Send + Sync>,
    pub on_save_as: Box<dyn Fn() + Send + Sync>,
    pub on_copy: Box<dyn Fn() + Send + Sync>,
    pub on_done: Box<dyn Fn() + Send + Sync>,
    pub on_veil_toggle: Box<dyn Fn(bool) + Send + Sync>,
}

enum HeaderIcon {
    Undo,
    Cancel,
    SaveAs,
    Copy,
    Done,
    More,
}

fn icon_button(
    ui: &mut egui::Ui,
    icon: HeaderIcon,
    enabled: bool,
    fill: Color32,
    tooltip: &str,
) -> egui::Response {
    let size = Vec2::splat(28.0);
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(size, sense);
    let bg = if !enabled {
        KEY_FACE.gamma_multiply(0.6)
    } else if resp.hovered() {
        fill.linear_multiply(1.22)
    } else {
        fill
    };
    let fg = if enabled { HOUSING_TEXT } else { HOUSING_MUTED };
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(5), bg);
    p.rect_stroke(
        rect,
        CornerRadius::same(5),
        Stroke::new(1.0, KEY_EDGE),
        egui::StrokeKind::Inside,
    );

    let c = rect.center();
    let st = Stroke::new(1.7, fg);
    match icon {
        HeaderIcon::Undo => {
            // Curved arrow pointing left-up + arrowhead
            p.line_segment([c + Vec2::new(-5.0, -1.5), c + Vec2::new(2.0, -1.5)], st);
            p.line_segment([c + Vec2::new(2.0, -1.5), c + Vec2::new(5.5, 1.5)], st);
            p.line_segment([c + Vec2::new(5.5, 1.5), c + Vec2::new(2.0, 5.0)], st);
            p.line_segment([c + Vec2::new(2.0, 5.0), c + Vec2::new(-3.0, 5.0)], st);
            p.line_segment([c + Vec2::new(-5.5, -1.5), c + Vec2::new(-2.0, -5.0)], st);
            p.line_segment([c + Vec2::new(-5.5, -1.5), c + Vec2::new(-2.0, 2.0)], st);
        }
        HeaderIcon::Cancel => {
            p.line_segment([c + Vec2::new(-4.5, -4.5), c + Vec2::new(4.5, 4.5)], st);
            p.line_segment([c + Vec2::new(4.5, -4.5), c + Vec2::new(-4.5, 4.5)], st);
        }
        HeaderIcon::SaveAs => {
            // Tray + downward arrow
            p.line_segment([c + Vec2::new(0.0, -5.5), c + Vec2::new(0.0, 2.0)], st);
            p.line_segment([c + Vec2::new(-3.5, -1.0), c + Vec2::new(0.0, 2.5)], st);
            p.line_segment([c + Vec2::new(3.5, -1.0), c + Vec2::new(0.0, 2.5)], st);
            p.line_segment([c + Vec2::new(-5.5, 2.5), c + Vec2::new(-5.5, 5.5)], st);
            p.line_segment([c + Vec2::new(-5.5, 5.5), c + Vec2::new(5.5, 5.5)], st);
            p.line_segment([c + Vec2::new(5.5, 5.5), c + Vec2::new(5.5, 2.5)], st);
        }
        HeaderIcon::Copy => {
            // Two overlapping sheets
            let back = Rect::from_center_size(c + Vec2::new(-1.5, -1.5), Vec2::new(8.0, 9.5));
            let front = Rect::from_center_size(c + Vec2::new(2.0, 2.0), Vec2::new(8.0, 9.5));
            p.rect_stroke(back, CornerRadius::same(1), Stroke::new(1.3, fg), egui::StrokeKind::Inside);
            p.rect_filled(front, CornerRadius::same(1), bg);
            p.rect_stroke(front, CornerRadius::same(1), Stroke::new(1.3, fg), egui::StrokeKind::Inside);
        }
        HeaderIcon::Done => {
            // Checkmark
            let chk = Stroke::new(2.0, fg);
            p.line_segment([c + Vec2::new(-5.0, 0.5), c + Vec2::new(-1.2, 4.2)], chk);
            p.line_segment([c + Vec2::new(-1.2, 4.2), c + Vec2::new(5.5, -3.8)], chk);
        }
        HeaderIcon::More => {
            for dx in [-4.5_f32, 0.0, 4.5] {
                p.circle_filled(c + Vec2::new(dx, 0.0), 1.4, fg);
            }
        }
    }

    let resp = if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    };
    resp.on_hover_text(tooltip)
}

pub struct LivePreviewApp {
    shared: Arc<Mutex<PreviewSharedState>>,
    callbacks: LivePreviewCallbacks,
    debug_mode: bool,
    preview_zoom: f64,
    zoom_origin: Option<(f64, f64)>,
    last_view: Option<(f64, f64, f64, f64)>, // (base_scale, scale, origin_x, origin_y)
    minimap_tex: Option<TextureHandle>,
    detail_tex: Option<TextureHandle>,
    last_rendered_rev: u64,
    last_rendered_zoom: f64,
    last_rendered_slot: (usize, usize),
    options_open: bool,
}

impl LivePreviewApp {
    pub fn new(
        shared: Arc<Mutex<PreviewSharedState>>,
        callbacks: LivePreviewCallbacks,
        debug_mode: bool,
    ) -> Self {
        Self {
            shared,
            callbacks,
            debug_mode,
            preview_zoom: 1.0,
            zoom_origin: None,
            last_view: None,
            minimap_tex: None,
            detail_tex: None,
            last_rendered_rev: u64::MAX,
            last_rendered_zoom: -1.0,
            last_rendered_slot: (0, 0),
            options_open: false,
        }
    }

    fn frame_to_color_image(frame: &RgbFrame) -> ColorImage {
        ColorImage::from_rgb([frame.width, frame.height], &frame.data)
    }

    fn sync_window_rect(&self, ctx: &egui::Context) {
        let info = ctx.input(|i| i.viewport().clone());
        if let Some(rect) = info.outer_rect {
            let ppp = info.native_pixels_per_point.unwrap_or(1.0);
            if let Ok(mut st) = self.shared.lock() {
                st.window_rect = WindowRect {
                    x: (rect.min.x * ppp).round() as i32,
                    y: (rect.min.y * ppp).round() as i32,
                    width: (rect.width() * ppp).round() as i32,
                    height: (rect.height() * ppp).round() as i32,
                };
            }
        }
    }
}

impl eframe::App for LivePreviewApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        {
            let mut st = self.shared.lock().unwrap();
            if st.egui_ctx.is_none() {
                st.egui_ctx = Some(ctx.clone());
            }
            if st.should_close {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                return;
            }
            if st.raise_preview {
                st.raise_preview = false;
                ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(
                    egui::WindowLevel::Normal,
                ));
                ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(
                    egui::WindowLevel::AlwaysOnTop,
                ));
            }
        }
        self.sync_window_rect(&ctx);

        let (
            snapshot,
            snap_rev,
            status,
            debug_info,
            mut tolerance,
            mut keep_sides,
            mut veil_on,
            mut open_after_done,
        ) = {
            let st = self.shared.lock().unwrap();
            (
                st.snapshot.clone(),
                st.snapshot_rev,
                st.status.clone(),
                st.debug_info,
                st.tolerance,
                st.keep_static_sides,
                st.veil_enabled,
                st.open_folder_after_done,
            )
        };

        let mut visuals = egui::Visuals::dark();
        visuals.panel_fill = HOUSING;
        visuals.window_fill = HOUSING;
        ctx.set_visuals(visuals);

        // Top key housing bar with compact minimal icon buttons
        egui::Panel::top("header")
            .frame(egui::Frame::new().fill(HOUSING).inner_margin(PAD))
            .show(ui, |ui| {
                let header_res = ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(GAP, GAP);
                    ui.label(
                        egui::RichText::new("LongScreenshot")
                            .strong()
                            .size(15.0)
                            .color(HOUSING_TEXT),
                    );

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(GAP, GAP);
                        let accepting = status.accepting_input;

                        let menu_resp =
                            icon_button(ui, HeaderIcon::More, true, KEY_FACE, "Options");
                        if menu_resp.clicked() {
                            self.options_open = !self.options_open;
                        }

                        if icon_button(
                            ui,
                            HeaderIcon::Done,
                            accepting,
                            KEY_GO,
                            "Done — save & copy to clipboard (Esc)",
                        )
                        .clicked()
                        {
                            (self.callbacks.on_done)();
                        }

                        if icon_button(
                            ui,
                            HeaderIcon::Copy,
                            accepting,
                            KEY_FACE,
                            "Copy current stitch to clipboard",
                        )
                        .clicked()
                        {
                            (self.callbacks.on_copy)();
                        }

                        if icon_button(
                            ui,
                            HeaderIcon::SaveAs,
                            accepting,
                            KEY_FACE,
                            "Save As...",
                        )
                        .clicked()
                        {
                            (self.callbacks.on_save_as)();
                        }

                        if icon_button(
                            ui,
                            HeaderIcon::Cancel,
                            accepting,
                            KEY_FACE,
                            "Cancel without saving",
                        )
                        .clicked()
                        {
                            (self.callbacks.on_cancel)();
                        }

                        if icon_button(
                            ui,
                            HeaderIcon::Undo,
                            accepting && status.can_undo,
                            KEY_FACE,
                            "Undo last step",
                        )
                        .clicked()
                        {
                            (self.callbacks.on_undo)();
                        }

                        if self.options_open {
                            egui::Area::new(ui.make_persistent_id("options_popup"))
                                .order(egui::Order::Foreground)
                                .fixed_pos(
                                    menu_resp.rect.right_bottom() + Vec2::new(-220.0, 4.0),
                                )
                                .show(&ctx, |ui| {
                                    egui::Frame::popup(ui.style())
                                        .fill(KEY_FACE)
                                        .stroke(Stroke::new(1.0, KEY_EDGE))
                                        .show(ui, |ui| {
                                            if ui
                                                .checkbox(
                                                    &mut veil_on,
                                                    "Dim outside the capture area",
                                                )
                                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                                .changed()
                                            {
                                                if let Ok(mut st) = self.shared.lock() {
                                                    st.veil_enabled = veil_on;
                                                }
                                                (self.callbacks.on_veil_toggle)(veil_on);
                                                self.options_open = false;
                                            }
                                            if ui
                                                .checkbox(
                                                    &mut keep_sides,
                                                    "Keep side panels that don't scroll",
                                                )
                                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                                .changed()
                                            {
                                                if let Ok(mut st) = self.shared.lock() {
                                                    st.keep_static_sides = keep_sides;
                                                }
                                                self.options_open = false;
                                            }
                                            if ui
                                                .checkbox(
                                                    &mut open_after_done,
                                                    "Open folder & select file after Done",
                                                )
                                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                                .changed()
                                            {
                                                if let Ok(mut st) = self.shared.lock() {
                                                    st.open_folder_after_done = open_after_done;
                                                }
                                                self.options_open = false;
                                            }
                                        });
                                });
                        }
                    });
                });

                if header_res.response.interact(egui::Sense::drag()).drag_started() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                }

                if self.debug_mode {
                    ui.add_space(GAP);
                    egui::Frame::new()
                        .fill(KEY_FACE)
                        .inner_margin(6.0)
                        .show(ui, |ui| {
                            let state_title = {
                                let mut c = status.capture_state.chars();
                                match c.next() {
                                    None => String::new(),
                                    Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                                }
                            };
                            let dims = status.total_dimensions.replace('x', " × ");
                            ui.label(
                                egui::RichText::new(format!(
                                    "{state_title}  ·  {dims} px  ·  {} strips",
                                    status.successful_merges
                                ))
                                .strong()
                                .color(HOUSING_TEXT),
                            );
                            if let Some(ref snap) = snapshot {
                                ui.label(
                                    egui::RichText::new(format!(
                                        "Total Height: {} × {}px",
                                        snap.width, snap.height
                                    ))
                                    .color(HOUSING_MUTED),
                                );
                            } else {
                                ui.label(
                                    egui::RichText::new("Total Height: 0px").color(HOUSING_MUTED),
                                );
                            }
                            ui.label(
                                egui::RichText::new(format!(
                                    "Frame Time: {:.1}ms",
                                    debug_info.frame_ms
                                ))
                                .color(HOUSING_MUTED),
                            );
                            ui.label(
                                egui::RichText::new(format!(
                                    "Static: top={}px, bottom={}px",
                                    debug_info.static_top, debug_info.static_bottom
                                ))
                                .color(HOUSING_MUTED),
                            );
                            ui.label(
                                egui::RichText::new(format!(
                                    "Match Score: {:.3}",
                                    debug_info.score
                                ))
                                .color(HOUSING_MUTED),
                            );
                            ui.horizontal(|ui| {
                                ui.label(egui::RichText::new("Tolerance:").color(HOUSING_MUTED));
                                if ui
                                    .add(egui::Slider::new(&mut tolerance, 5..=50))
                                    .changed()
                                {
                                    if let Ok(mut st) = self.shared.lock() {
                                        st.tolerance = tolerance;
                                    }
                                }
                            });
                        });
                }
            });

        // Bottom pen carriage bar with nib, status text, move drag & resize grip
        egui::Panel::bottom("carriage")
            .frame(egui::Frame::new().fill(HOUSING).inner_margin(PAD))
            .show(ui, |ui| {
                let rect = ui.available_rect_before_wrap();
                let desired_h = 40.0_f32.max(rect.height().min(64.0));
                let (bar_rect, resp) = ui.allocate_exact_size(
                    Vec2::new(rect.width(), desired_h),
                    egui::Sense::drag(),
                );

                let ink = if status.last_result_failed {
                    EVENT
                } else {
                    PEN
                };
                let painter = ui.painter_at(bar_rect);

                // Fountain pen nib at SCALE_W + MARGIN_GAP
                let pen_x = bar_rect.min.x + SCALE_W + MARGIN_GAP;
                let nib_top = bar_rect.min.y + 4.0;
                let char_h = 16.0_f32;
                let half = 4.0_f32;
                let nib_pts = vec![
                    Pos2::new(pen_x, nib_top),
                    Pos2::new(pen_x + half, nib_top + char_h * 0.45),
                    Pos2::new(pen_x + half, nib_top + char_h),
                    Pos2::new(pen_x - half, nib_top + char_h),
                    Pos2::new(pen_x - half, nib_top + char_h * 0.45),
                ];
                painter.add(egui::Shape::convex_polygon(nib_pts, ink, Stroke::NONE));
                painter.line_segment(
                    [
                        Pos2::new(pen_x, nib_top + 2.0),
                        Pos2::new(pen_x, nib_top + char_h * 0.55),
                    ],
                    Stroke::new(1.0, HOUSING),
                );

                // Text area
                let text_x = pen_x + half + PAD;
                let hint = if status.last_result_failed && !status.failure_hint.is_empty() {
                    &status.failure_hint
                } else {
                    &status.recommendation
                };
                let mut cursor_y = bar_rect.min.y + 2.0;
                if !status.last_result.is_empty() {
                    let res_color = if status.last_result_failed {
                        Color32::from_rgb(235, 110, 100)
                    } else {
                        HOUSING_TEXT
                    };
                    painter.text(
                        Pos2::new(text_x, cursor_y),
                        egui::Align2::LEFT_TOP,
                        &status.last_result,
                        FontId::proportional(13.0),
                        res_color,
                    );
                    cursor_y += 16.0;
                }
                if !hint.is_empty() {
                    painter.text(
                        Pos2::new(text_x, cursor_y),
                        egui::Align2::LEFT_TOP,
                        hint,
                        FontId::proportional(11.5),
                        HOUSING_MUTED,
                    );
                }

                // Bottom-right diagonal resize grip
                for offset in [4.0_f32, 8.0, 12.0] {
                    painter.line_segment(
                        [
                            Pos2::new(bar_rect.max.x - offset, bar_rect.max.y),
                            Pos2::new(bar_rect.max.x, bar_rect.max.y - offset),
                        ],
                        Stroke::new(1.0, KEY_EDGE),
                    );
                }

                let grip_rect = Rect::from_min_max(
                    Pos2::new(bar_rect.max.x - GRIP - GAP, bar_rect.max.y - GRIP - GAP),
                    bar_rect.max,
                );
                if let Some(pos) = resp.hover_pos() {
                    if grip_rect.contains(pos) {
                        ctx.set_cursor_icon(egui::CursorIcon::ResizeNwSe);
                    }
                }
                if resp.drag_started() {
                    if let Some(pos) = resp.interact_pointer_pos() {
                        if grip_rect.contains(pos) {
                            ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(
                                egui::ResizeDirection::SouthEast,
                            ));
                        } else {
                            ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                        }
                    }
                }
            });

        // Central Chart Paper Panel
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(PAPER).inner_margin(0.0))
            .show(ui, |ui| {
                let paper_rect = ui.available_rect_before_wrap();
                let resp = ui.allocate_rect(paper_rect, egui::Sense::click_and_drag());
                let painter = ui.painter_at(paper_rect);
                painter.rect_filled(paper_rect, 0.0, PAPER);

                let paper_w = paper_rect.width().max(1.0);
                let paper_h = paper_rect.height().max(1.0);
                let slot_h = (paper_h - PAD * 2.0).max(1.0);
                let detail_left = SCALE_W + MARGIN_GAP + MINIMAP_W + LENS_GAP;
                let slot_w = (paper_w - detail_left - MARGIN_RIGHT).max(1.0);

                // Vertical grid lines
                let mut gx = GRID_COLUMN;
                let mut col_idx = 1usize;
                while gx < paper_w {
                    let color = if col_idx.is_multiple_of(5) {
                        GRID_MAJOR
                    } else {
                        GRID_MINOR
                    };
                    painter.line_segment(
                        [
                            Pos2::new(paper_rect.min.x + gx, paper_rect.min.y),
                            Pos2::new(paper_rect.min.x + gx, paper_rect.max.y),
                        ],
                        Stroke::new(1.0, color),
                    );
                    gx += GRID_COLUMN;
                    col_idx += 1;
                }
                painter.line_segment(
                    [
                        Pos2::new(paper_rect.min.x + SCALE_W, paper_rect.min.y),
                        Pos2::new(paper_rect.min.x + SCALE_W, paper_rect.max.y),
                    ],
                    Stroke::new(1.0, GRID_MAJOR),
                );

                let Some(snap) = snapshot else {
                    return;
                };

                // Handle Ctrl+Wheel zoom & double-click reset
                if resp.double_clicked() {
                    self.preview_zoom = 1.0;
                    self.zoom_origin = None;
                }
                let ctrl_down = ctx.input(|i| i.modifiers.ctrl);
                let scroll_y = ctx.input(|i| i.smooth_scroll_delta.y);
                if ctrl_down && scroll_y.abs() > 0.0 {
                    if let Some(pointer) = resp.hover_pos() {
                        if let Some((base_scale, scale, origin_x, origin_y)) = self.last_view {
                            let px = (pointer.x - paper_rect.min.x - detail_left) as f64;
                            let py = (pointer.y - paper_rect.min.y - PAD) as f64;
                            let anchor_x = origin_x + px / scale;
                            let anchor_y = origin_y + py / scale;
                            let max_zoom = 3.0_f64.max(2.0 / base_scale);
                            self.preview_zoom =
                                next_preview_zoom(self.preview_zoom, scroll_y as f64, 1.0, max_zoom);
                            if (self.preview_zoom - 1.0).abs() < 0.001 {
                                self.zoom_origin = None;
                            } else {
                                let new_scale = base_scale * self.preview_zoom;
                                self.zoom_origin =
                                    Some((anchor_x - px / new_scale, anchor_y - py / new_scale));
                            }
                        }
                    }
                }

                let w = snap.width;
                let h = snap.height;
                let map_scale = compute_fit_scale(
                    w,
                    h,
                    MINIMAP_W as usize,
                    slot_h as usize,
                    1.0,
                );
                let map_w = ((w as f64 * map_scale).round() as usize).max(2);
                let map_h = ((h as f64 * map_scale).round() as usize).max(1);
                let map_x = SCALE_W + MARGIN_GAP + (MINIMAP_W - map_w as f32) / 2.0;

                // Horizontal grid rules aligned to minimap scale
                let step = scale_step(map_scale);
                let minor = step as f64 / 5.0;
                let mut idx = 0usize;
                loop {
                    let y = PAD + (idx as f64 * minor * map_scale) as f32;
                    if y >= paper_h {
                        break;
                    }
                    let color = if idx.is_multiple_of(5) { GRID_MAJOR } else { GRID_MINOR };
                    painter.line_segment(
                        [
                            Pos2::new(paper_rect.min.x + SCALE_W, paper_rect.min.y + y),
                            Pos2::new(paper_rect.max.x, paper_rect.min.y + y),
                        ],
                        Stroke::new(1.0, color),
                    );
                    idx += 1;
                }

                // Detail view math
                let base_scale = 1.0_f64.min(slot_w as f64 / w.max(1) as f64);
                let scale = base_scale * self.preview_zoom;
                let view_w = slot_w as f64 / scale;
                let view_h = slot_h as f64 / scale;
                let (mut origin_x, mut origin_y) = match self.zoom_origin {
                    None => (
                        0.0,
                        snap.viewport_top as f64 + (snap.viewport_height as f64 - view_h) / 2.0,
                    ),
                    Some(o) => o,
                };
                origin_x = if view_w >= w as f64 {
                    (w as f64 - view_w) / 2.0
                } else {
                    origin_x.clamp(0.0, w as f64 - view_w)
                };
                origin_y = if view_h >= h as f64 {
                    0.0
                } else {
                    origin_y.clamp(0.0, h as f64 - view_h)
                };
                self.last_view = Some((base_scale, scale, origin_x, origin_y));

                let src_x0 = (origin_x.floor() as isize).max(0) as usize;
                let src_y0 = (origin_y.floor() as isize).max(0) as usize;
                let src_x1 = (origin_x + view_w).ceil().min(w as f64).max(1.0) as usize;
                let src_y1 = (origin_y + view_h).ceil().min(h as f64).max(1.0) as usize;

                let disp_x = detail_left + ((src_x0 as f64 - origin_x) * scale) as f32;
                let disp_y = PAD + ((src_y0 as f64 - origin_y) * scale) as f32;
                let disp_w = (((src_x1 - src_x0) as f64 * scale).round() as usize).max(1);
                let disp_h = (((src_y1 - src_y0) as f64 * scale).round() as usize).max(1);

                let current_slot = (paper_w as usize, paper_h as usize);
                if self.last_rendered_rev != snap_rev
                    || (self.last_rendered_zoom - self.preview_zoom).abs() > 0.0001
                    || self.last_rendered_slot != current_slot
                {
                    let mini_rgb = snap.render_region((0, 0, w, h), (map_w, map_h), ResampleMode::Box);
                    let mini_img = Self::frame_to_color_image(&mini_rgb);
                    let mini_opts = TextureOptions {
                        magnification: TextureFilter::Linear,
                        minification: TextureFilter::Linear,
                        ..Default::default()
                    };
                    self.minimap_tex =
                        Some(ctx.load_texture("minimap", mini_img, mini_opts));

                    let resample = if scale > 1.0 {
                        ResampleMode::Nearest
                    } else {
                        ResampleMode::Box
                    };
                    let det_rgb =
                        snap.render_region((src_x0, src_y0, src_x1, src_y1), (disp_w, disp_h), resample);
                    let det_img = Self::frame_to_color_image(&det_rgb);
                    let det_filter = if scale > 1.0 {
                        TextureFilter::Nearest
                    } else {
                        TextureFilter::Linear
                    };
                    let det_opts = TextureOptions {
                        magnification: det_filter,
                        minification: det_filter,
                        ..Default::default()
                    };
                    self.detail_tex = Some(ctx.load_texture("detail", det_img, det_opts));

                    self.last_rendered_rev = snap_rev;
                    self.last_rendered_zoom = self.preview_zoom;
                    self.last_rendered_slot = current_slot;
                }

                if let Some(tex) = &self.minimap_tex {
                    let r = Rect::from_min_size(
                        Pos2::new(paper_rect.min.x + map_x, paper_rect.min.y + PAD),
                        Vec2::new(map_w as f32, map_h as f32),
                    );
                    painter.image(
                        tex.id(),
                        r,
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                        Color32::WHITE,
                    );
                    painter.rect_stroke(
                        r.expand(1.0),
                        0.0,
                        Stroke::new(1.0, GRID_MAJOR),
                        egui::StrokeKind::Outside,
                    );
                }

                if let Some(tex) = &self.detail_tex {
                    let r = Rect::from_min_size(
                        Pos2::new(paper_rect.min.x + disp_x, paper_rect.min.y + disp_y),
                        Vec2::new(disp_w as f32, disp_h as f32),
                    );
                    painter.image(
                        tex.id(),
                        r,
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                        Color32::WHITE,
                    );
                    painter.rect_stroke(
                        r.expand(1.0),
                        0.0,
                        Stroke::new(1.0, GRID_MAJOR),
                        egui::StrokeKind::Outside,
                    );
                }

                // Pixel ruler ticks & numerals
                let header_h = 22.0_f32;
                let mut r_idx = 0usize;
                loop {
                    let y = PAD + (r_idx as f64 * step as f64 / 5.0 * map_scale) as f32;
                    if y >= paper_h {
                        break;
                    }
                    let major = r_idx.is_multiple_of(5);
                    let tick = if major { 7.0 } else { 3.0 };
                    painter.line_segment(
                        [
                            Pos2::new(paper_rect.min.x + SCALE_W - tick, paper_rect.min.y + y),
                            Pos2::new(paper_rect.min.x + SCALE_W, paper_rect.min.y + y),
                        ],
                        Stroke::new(1.0, SCALE_INK),
                    );
                    if major && y > header_h {
                        let label = format_thousands((r_idx / 5) * step);
                        painter.text(
                            Pos2::new(paper_rect.min.x + SCALE_W - tick - GAP, paper_rect.min.y + y),
                            egui::Align2::RIGHT_CENTER,
                            label,
                            FontId::monospace(10.5),
                            SCALE_INK,
                        );
                    }
                    r_idx += 1;
                }
                painter.rect_filled(
                    Rect::from_min_size(paper_rect.min, Vec2::new(SCALE_W - 1.0, header_h)),
                    0.0,
                    PAPER,
                );
                painter.text(
                    Pos2::new(paper_rect.min.x + SCALE_W - GAP, paper_rect.min.y + GAP),
                    egui::Align2::RIGHT_TOP,
                    "px",
                    FontId::monospace(10.5),
                    SCALE_INK,
                );

                // Lens bracket on minimap
                let lens_top = paper_rect.min.y + PAD + (src_y0 as f64 * map_scale) as f32;
                let lens_bot = paper_rect.min.y + PAD + (src_y1 as f64 * map_scale) as f32;
                let lens_x = paper_rect.min.x + map_x + map_w as f32 + 7.0;
                painter.line_segment(
                    [Pos2::new(lens_x - 4.0, lens_top), Pos2::new(lens_x, lens_top)],
                    Stroke::new(1.0, SCALE_INK),
                );
                painter.line_segment(
                    [Pos2::new(lens_x, lens_top), Pos2::new(lens_x, lens_bot)],
                    Stroke::new(1.0, SCALE_INK),
                );
                painter.line_segment(
                    [Pos2::new(lens_x, lens_bot), Pos2::new(lens_x - 4.0, lens_bot)],
                    Stroke::new(1.0, SCALE_INK),
                );

                // Screen marker on minimap & detail
                let marker_color = if snap.lost { EVENT } else { PEN };
                let scr_top = snap.viewport_top as f64;
                let scr_bot = (snap.viewport_top + snap.viewport_height) as f64;

                let m_top = paper_rect.min.y + PAD + (scr_top * map_scale) as f32;
                let m_bot = paper_rect.min.y + PAD + (scr_bot * map_scale) as f32;
                let m_rect = Rect::from_min_size(
                    Pos2::new(paper_rect.min.x + map_x - 3.0, m_top),
                    Vec2::new(map_w as f32 + 6.0, (m_bot - m_top).max(3.0)),
                );
                let fill = Color32::from_rgba_unmultiplied(
                    marker_color.r(),
                    marker_color.g(),
                    marker_color.b(),
                    70,
                );
                painter.rect_filled(m_rect, 0.0, fill);
                painter.rect_stroke(
                    m_rect,
                    0.0,
                    Stroke::new(1.0, marker_color),
                    egui::StrokeKind::Outside,
                );

                let d_top = paper_rect.min.y + PAD + ((scr_top - origin_y) * scale) as f32;
                let d_bot = paper_rect.min.y + PAD + ((scr_bot - origin_y) * scale) as f32;
                let d_rect = Rect::from_min_max(
                    Pos2::new(paper_rect.min.x + disp_x - 2.0, d_top),
                    Pos2::new(paper_rect.min.x + disp_x + disp_w as f32 + 2.0, d_bot),
                );
                painter.rect_stroke(
                    d_rect,
                    0.0,
                    Stroke::new(2.0, marker_color),
                    egui::StrokeKind::Outside,
                );
            });
    }
}

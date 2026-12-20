use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Color32, ColorImage, CornerRadius, Stroke, TextureHandle, TextureOptions, Vec2,
};
use longscreenshot::config::AppConfig;

use crate::hotkey::{
    install_shortcut, is_installed, open_folder, open_url, pick_folder, set_autostart,
    uninstall_app,
};
use crate::tray::{
    ensure_daemon_running, notify_daemon_quit, notify_daemon_reload, query_hotkey_status,
    HotkeyStatus,
};
use crate::updater::{
    check_for_update, perform_self_update, ReleaseInfo, UpdateCheckOutcome, REPO_URL,
};

// Modern deep-slate + luminous teal/indigo palette
const BG_CANVAS: Color32 = Color32::from_rgb(18, 22, 26);
const BG_CARD: Color32 = Color32::from_rgb(27, 33, 40);
const BG_SURFACE: Color32 = Color32::from_rgb(36, 44, 53);
const BORDER_SUBTLE: Color32 = Color32::from_rgb(47, 58, 70);
const ACCENT: Color32 = Color32::from_rgb(92, 164, 156);
const INDIGO: Color32 = Color32::from_rgb(108, 92, 231);
const GO_BG: Color32 = Color32::from_rgb(31, 157, 85);
const DANGER_BG: Color32 = Color32::from_rgb(205, 62, 54);
const WARN_AMBER: Color32 = Color32::from_rgb(235, 179, 71);
const TEXT_MAIN: Color32 = Color32::from_rgb(237, 242, 247);
const TEXT_MUTED: Color32 = Color32::from_rgb(139, 152, 168);

pub fn load_app_icon() -> Option<egui::IconData> {
    let bytes = include_bytes!("../assets/icon.png");
    let decoder = png::Decoder::new(std::io::Cursor::new(bytes.as_slice()));
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).ok()?;
    Some(egui::IconData {
        rgba: buf[..info.buffer_size()].to_vec(),
        width: info.width,
        height: info.height,
    })
}

fn load_icon_color_image() -> Option<ColorImage> {
    let icon = load_app_icon()?;
    Some(ColorImage::from_rgba_unmultiplied(
        [icon.width as usize, icon.height as usize],
        &icon.rgba,
    ))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum HubTab {
    Capture,
    Settings,
    About,
}

#[derive(Clone, Debug)]
pub enum HubOutcome {
    StartCapture(AppConfig),
    Quit,
}

#[derive(Clone, Debug)]
enum UpdateUiState {
    Idle,
    Checking,
    UpToDateChecked,
    Available(ReleaseInfo),
    Updating,
    Error(String),
}

pub struct HubApp {
    config: AppConfig,
    save_dir_input: String,
    tab: HubTab,
    recording_hotkey: bool,
    confirm_uninstall: bool,
    installed: bool,
    hotkey_status: HotkeyStatus,
    last_status_poll: Instant,
    copied_until: HashMap<&'static str, Instant>,
    transient_status: Option<(String, bool, Instant)>,
    update_state: Arc<Mutex<UpdateUiState>>,
    icon_tex: Option<TextureHandle>,
    outcome: Arc<Mutex<HubOutcome>>,
}

impl HubApp {
    pub fn new(config: AppConfig, outcome: Arc<Mutex<HubOutcome>>) -> Self {
        let save_dir_input = config.save_dir.to_string_lossy().into_owned();
        let update_state = Arc::new(Mutex::new(UpdateUiState::Idle));

        if config.auto_check_updates {
            let st = Arc::clone(&update_state);
            std::thread::spawn(move || {
                if let UpdateCheckOutcome::Available(info) = check_for_update() {
                    *st.lock().unwrap() = UpdateUiState::Available(info);
                }
            });
        }

        Self {
            config,
            save_dir_input,
            tab: HubTab::Capture,
            recording_hotkey: false,
            confirm_uninstall: false,
            installed: is_installed(),
            hotkey_status: query_hotkey_status(),
            last_status_poll: Instant::now(),
            copied_until: HashMap::new(),
            transient_status: None,
            update_state,
            icon_tex: None,
            outcome,
        }
    }

    fn set_transient(&mut self, msg: impl Into<String>, is_err: bool) {
        self.transient_status = Some((msg.into(), is_err, Instant::now() + Duration::from_secs(3)));
    }

    fn copy_button(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        id: &'static str,
        value: &str,
    ) {
        let is_copied = self
            .copied_until
            .get(id)
            .is_some_and(|&until| Instant::now() < until);

        if is_copied {
            ctx.request_repaint_after(Duration::from_millis(200));
            let btn = egui::Button::new(
                egui::RichText::new("Copied!")
                    .size(11.5)
                    .strong()
                    .color(TEXT_MAIN),
            )
            .fill(GO_BG)
            .stroke(Stroke::NONE)
            .corner_radius(CornerRadius::same(6));
            let _ = ui.add(btn);
        } else {
            let btn = egui::Button::new(
                egui::RichText::new("Copy").size(11.5).color(TEXT_MAIN),
            )
            .fill(BG_SURFACE)
            .stroke(Stroke::new(1.0, BORDER_SUBTLE))
            .corner_radius(CornerRadius::same(6));
            if ui
                .add(btn)
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                ctx.copy_text(value.to_string());
                self.copied_until
                    .insert(id, Instant::now() + Duration::from_secs(2));
                ctx.request_repaint_after(Duration::from_millis(200));
            }
        }
    }

    fn draw_keycaps_rtl(ui: &mut egui::Ui, combo: &str) {
        let parts: Vec<&str> = combo
            .split('+')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        // Inside a right_to_left row, emit in reverse so visual order is left-to-right (e.g. Ctrl + Alt + E)
        for (i, part) in parts.iter().rev().enumerate() {
            if i > 0 {
                ui.label(egui::RichText::new("+").size(11.0).color(TEXT_MUTED));
            }
            egui::Frame::new()
                .fill(BG_SURFACE)
                .stroke(Stroke::new(1.0, BORDER_SUBTLE))
                .corner_radius(CornerRadius::same(5))
                .inner_margin(Vec2::new(7.0, 2.0))
                .show(ui, |ui| {
                    ui.label(
                        egui::RichText::new(*part)
                            .monospace()
                            .strong()
                            .size(11.5)
                            .color(TEXT_MAIN),
                    );
                });
        }
    }

    fn trigger_manual_update_check(&self, ctx: &egui::Context) {
        let st = Arc::clone(&self.update_state);
        *st.lock().unwrap() = UpdateUiState::Checking;
        let ctx_c = ctx.clone();
        std::thread::spawn(move || {
            let next = match check_for_update() {
                UpdateCheckOutcome::Available(info) => UpdateUiState::Available(info),
                UpdateCheckOutcome::UpToDate => UpdateUiState::UpToDateChecked,
            };
            *st.lock().unwrap() = next;
            ctx_c.request_repaint();
        });
    }

    fn trigger_self_update(&self, release: ReleaseInfo, ctx: &egui::Context) {
        let st = Arc::clone(&self.update_state);
        *st.lock().unwrap() = UpdateUiState::Updating;
        let ctx_c = ctx.clone();
        std::thread::spawn(move || {
            if let Err(e) = perform_self_update(&release) {
                *st.lock().unwrap() = UpdateUiState::Error(e);
                ctx_c.request_repaint();
            }
        });
    }

    fn capture_recorded_hotkey(&mut self, ctx: &egui::Context) {
        if !self.recording_hotkey {
            return;
        }
        let recorded = ctx.input(|i| {
            if i.key_pressed(egui::Key::Escape) {
                return Some(None);
            }
            let mut mods = Vec::new();
            if i.modifiers.ctrl {
                mods.push("Ctrl");
            }
            if i.modifiers.alt {
                mods.push("Alt");
            }
            if i.modifiers.shift {
                mods.push("Shift");
            }
            if mods.is_empty() {
                return None;
            }
            for ev in &i.events {
                if let egui::Event::Key {
                    key, pressed: true, ..
                } = ev
                {
                    if let Some(name) = key_to_label(*key) {
                        mods.push(name);
                        return Some(Some(mods.join("+")));
                    }
                }
            }
            None
        });

        if let Some(res) = recorded {
            self.recording_hotkey = false;
            if let Some(hk) = res {
                self.config.hotkey = hk;
                let _ = self.config.save();
                notify_daemon_reload();
                self.hotkey_status = query_hotkey_status();
                self.set_transient(format!("Hotkey updated to {}", self.config.hotkey), false);
            }
        }
    }
}

fn key_to_label(key: egui::Key) -> Option<&'static str> {
    use egui::Key::*;
    Some(match key {
        A => "A", B => "B", C => "C", D => "D", E => "E", F => "F", G => "G",
        H => "H", I => "I", J => "J", K => "K", L => "L", M => "M", N => "N",
        O => "O", P => "P", Q => "Q", R => "R", S => "S", T => "T", U => "U",
        V => "V", W => "W", X => "X", Y => "Y", Z => "Z",
        Num0 => "0", Num1 => "1", Num2 => "2", Num3 => "3", Num4 => "4",
        Num5 => "5", Num6 => "6", Num7 => "7", Num8 => "8", Num9 => "9",
        F1 => "F1", F2 => "F2", F3 => "F3", F4 => "F4", F5 => "F5", F6 => "F6",
        F7 => "F7", F8 => "F8", F9 => "F9", F10 => "F10", F11 => "F11", F12 => "F12",
        _ => return None,
    })
}

impl eframe::App for HubApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if self.icon_tex.is_none() {
            if let Some(img) = load_icon_color_image() {
                self.icon_tex = Some(ctx.load_texture("hub_icon", img, TextureOptions::LINEAR));
            }
        }

        self.capture_recorded_hotkey(&ctx);
        if self.last_status_poll.elapsed() >= Duration::from_secs(1) {
            self.hotkey_status = query_hotkey_status();
            self.last_status_poll = Instant::now();
        }

        let mut visuals = egui::Visuals::dark();
        visuals.panel_fill = BG_CANVAS;
        visuals.window_fill = BG_CANVAS;
        visuals.widgets.noninteractive.bg_fill = BG_CARD;
        visuals.widgets.inactive.bg_fill = BG_SURFACE;
        visuals.widgets.hovered.bg_fill = Color32::from_rgb(46, 56, 68);
        ctx.set_visuals(visuals);

        // Top Header + Segmented Pill Navigation
        egui::Panel::top("hub_header")
            .frame(egui::Frame::new().fill(BG_CANVAS).inner_margin(Vec2::new(18.0, 14.0)))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    if let Some(tex) = &self.icon_tex {
                        ui.image((tex.id(), Vec2::splat(40.0)));
                        ui.add_space(8.0);
                    }
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new("LongScreenshot")
                                    .strong()
                                    .size(20.0)
                                    .color(TEXT_MAIN),
                            );
                            ui.add_space(6.0);
                            egui::Frame::new()
                                .fill(INDIGO.gamma_multiply(0.22))
                                .stroke(Stroke::new(1.0, INDIGO))
                                .corner_radius(CornerRadius::same(10))
                                .inner_margin(Vec2::new(8.0, 2.0))
                                .show(ui, |ui| {
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "v{}",
                                            env!("CARGO_PKG_VERSION")
                                        ))
                                        .strong()
                                        .size(11.0)
                                        .color(Color32::from_rgb(185, 178, 255)),
                                    );
                                });
                        });
                        ui.label(
                            egui::RichText::new("Real-time vertical scrolling capture & stitcher")
                                .size(12.0)
                                .color(TEXT_MUTED),
                        );
                    });
                });

                ui.add_space(12.0);
                // Segmented pill bar
                egui::Frame::new()
                    .fill(BG_CARD)
                    .stroke(Stroke::new(1.0, BORDER_SUBTLE))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Vec2::new(4.0, 4.0))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let avail = ui.available_width();
                            let tab_w = ((avail - 8.0) / 3.0).max(90.0);
                            for (tab, label) in [
                                (HubTab::Capture, "Capture"),
                                (HubTab::Settings, "Settings"),
                                (HubTab::About, "About & Donate"),
                            ] {
                                let active = self.tab == tab;
                                let btn = egui::Button::new(
                                    egui::RichText::new(label)
                                        .strong()
                                        .size(12.5)
                                        .color(if active { TEXT_MAIN } else { TEXT_MUTED }),
                                )
                                .fill(if active { BG_SURFACE } else { Color32::TRANSPARENT })
                                .stroke(if active {
                                    Stroke::new(1.0, ACCENT.gamma_multiply(0.7))
                                } else {
                                    Stroke::NONE
                                })
                                .min_size(Vec2::new(tab_w, 30.0))
                                .corner_radius(CornerRadius::same(7));
                                if ui
                                    .add(btn)
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .clicked()
                                {
                                    self.tab = tab;
                                    self.confirm_uninstall = false;
                                }
                            }
                        });
                    });
            });

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BG_CANVAS).inner_margin(Vec2::new(18.0, 6.0)))
            .show(ui, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    // Live Update Banner (if newer release is available)
                    let upd = self.update_state.lock().unwrap().clone();
                    if let UpdateUiState::Available(info) = upd {
                        egui::Frame::new()
                            .fill(INDIGO.gamma_multiply(0.18))
                            .stroke(Stroke::new(1.0, INDIGO))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(10.0)
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "New version available: {}",
                                            info.tag_name
                                        ))
                                        .strong()
                                        .color(TEXT_MAIN),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if ui
                                                .button("Release Page")
                                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                                .clicked()
                                            {
                                                open_url(&info.html_url);
                                            }
                                            if info.download_url.is_some()
                                                && ui
                                                    .add(
                                                        egui::Button::new(
                                                            egui::RichText::new("Update Now")
                                                                .strong()
                                                                .color(TEXT_MAIN),
                                                        )
                                                        .fill(GO_BG),
                                                    )
                                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                                    .clicked()
                                            {
                                                self.trigger_self_update(info.clone(), &ctx);
                                            }
                                        },
                                    );
                                });
                            });
                        ui.add_space(10.0);
                    } else if let UpdateUiState::Updating = upd {
                        egui::Frame::new()
                            .fill(BG_CARD)
                            .stroke(Stroke::new(1.0, ACCENT))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(10.0)
                            .show(ui, |ui| {
                                ui.label(
                                    egui::RichText::new("Downloading and installing update...")
                                        .color(ACCENT),
                                );
                            });
                        ui.add_space(10.0);
                    }

                    match self.tab {
                        HubTab::Capture => self.draw_capture_tab(ui, &ctx),
                        HubTab::Settings => self.draw_settings_tab(ui, &ctx),
                        HubTab::About => self.draw_about_tab(ui, &ctx),
                    }

                    // Auto-expiring 3-second feedback (only for Save / Register / Uninstall actions)
                    if let Some((ref msg, is_err, until)) = self.transient_status.clone() {
                        if Instant::now() < until {
                            ctx.request_repaint_after(Duration::from_millis(250));
                            ui.add_space(10.0);
                            egui::Frame::new()
                                .fill(BG_CARD)
                                .stroke(Stroke::new(
                                    1.0,
                                    if is_err { DANGER_BG } else { ACCENT },
                                ))
                                .corner_radius(CornerRadius::same(8))
                                .inner_margin(8.0)
                                .show(ui, |ui| {
                                    ui.label(
                                        egui::RichText::new(msg).size(12.0).color(if is_err {
                                            Color32::from_rgb(245, 130, 120)
                                        } else {
                                            ACCENT
                                        }),
                                    );
                                });
                        } else {
                            self.transient_status = None;
                        }
                    }

                    ui.add_space(12.0);
                });
            });
    }
}

impl HubApp {
    fn draw_capture_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        // 1. Hero Start Capture Card
        egui::Frame::new()
            .fill(BG_CARD)
            .stroke(Stroke::new(1.0, BORDER_SUBTLE))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(14.0)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    egui::RichText::new("Capture Scrolling Content")
                        .strong()
                        .size(15.5)
                        .color(TEXT_MAIN),
                );
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(
                        "Drag a box around any window or webpage, scroll freely, and press Done or Esc.",
                    )
                    .size(12.0)
                    .color(TEXT_MUTED),
                );
                ui.add_space(12.0);

                let btn_size = Vec2::new(ui.available_width(), 40.0);
                let (btn_rect, start_resp) = ui.allocate_exact_size(btn_size, egui::Sense::click());
                let fill = if start_resp.hovered() {
                    Color32::from_rgb(38, 178, 98)
                } else {
                    GO_BG
                };
                let p = ui.painter();
                p.rect_filled(btn_rect, CornerRadius::same(8), fill);

                let font = egui::FontId::proportional(15.0);
                let galley = p.layout_no_wrap("Start Capture".to_string(), font, TEXT_MAIN);
                let icon_w = 10.0_f32;
                let gap = 8.0_f32;
                let total_w = icon_w + gap + galley.size().x;
                let start_x = btn_rect.center().x - total_w * 0.5;
                let tri_center = egui::Pos2::new(start_x + icon_w * 0.5, btn_rect.center().y);
                p.add(egui::Shape::convex_polygon(
                    vec![
                        tri_center + Vec2::new(-4.0, -5.5),
                        tri_center + Vec2::new(5.5, 0.0),
                        tri_center + Vec2::new(-4.0, 5.5),
                    ],
                    TEXT_MAIN,
                    Stroke::NONE,
                ));
                p.galley(
                    egui::Pos2::new(
                        start_x + icon_w + gap,
                        btn_rect.center().y - galley.size().y * 0.5,
                    ),
                    galley,
                    TEXT_MAIN,
                );
                let start_resp = start_resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                if start_resp.clicked() {
                    self.config.save_dir = std::path::PathBuf::from(self.save_dir_input.trim());
                    let _ = self.config.save();
                    *self.outcome.lock().unwrap() = HubOutcome::StartCapture(self.config.clone());
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });

        ui.add_space(8.0);

        // 2. Install / Register & Shortcut Integration Card (prominent on Home tab!)
        egui::Frame::new()
            .fill(BG_CARD)
            .stroke(Stroke::new(1.0, BORDER_SUBTLE))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(11.0)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new("System Shortcut & Install")
                            .strong()
                            .size(13.5)
                            .color(TEXT_MAIN),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let (txt, col, filled) = match (self.installed, self.hotkey_status) {
                            (_, HotkeyStatus::Active) => ("Active (instant)", ACCENT, true),
                            (_, HotkeyStatus::Conflict) => ("Hotkey Busy", WARN_AMBER, false),
                            (true, HotkeyStatus::NotRunning) => ("Registered", ACCENT, true),
                            (false, HotkeyStatus::NotRunning) => ("Not Registered", WARN_AMBER, false),
                        };
                        ui.label(egui::RichText::new(txt).size(11.5).strong().color(col));
                        let (dot_rect, _) =
                            ui.allocate_exact_size(Vec2::splat(10.0), egui::Sense::hover());
                        if filled {
                            ui.painter().circle_filled(dot_rect.center(), 4.0, col);
                        } else {
                            ui.painter().circle_stroke(
                                dot_rect.center(),
                                3.5,
                                Stroke::new(1.5, col),
                            );
                        }
                    });
                });
                ui.add_space(4.0);
                let sub_msg = if self.hotkey_status == HotkeyStatus::Conflict {
                    format!(
                        "{} is held by another app (or stale Explorer cache). Pick another shortcut in Settings or restart Explorer.",
                        self.config.hotkey
                    )
                } else {
                    "Runs a tiny background tray daemon (~2 MB) for instant (<5 ms) global hotkeys and Start Menu access."
                        .to_string()
                };
                ui.label(egui::RichText::new(sub_msg).size(11.5).color(
                    if self.hotkey_status == HotkeyStatus::Conflict {
                        WARN_AMBER
                    } else {
                        TEXT_MUTED
                    },
                ));
                ui.add_space(8.0);

                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new(if self.installed {
                                    "Update Shortcut"
                                } else {
                                    "Install / Register"
                                })
                                .strong()
                                .color(TEXT_MAIN),
                            )
                            .fill(ACCENT.gamma_multiply(0.35))
                            .stroke(Stroke::new(1.0, ACCENT))
                            .corner_radius(CornerRadius::same(6)),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        self.config.save_dir = std::path::PathBuf::from(self.save_dir_input.trim());
                        let _ = self.config.save();
                        match install_shortcut(&self.config.hotkey, self.config.start_on_login) {
                            Ok(()) => {
                                self.installed = true;
                                self.confirm_uninstall = false;
                                if self.config.run_in_background {
                                    ensure_daemon_running();
                                    notify_daemon_reload();
                                }
                                self.hotkey_status = query_hotkey_status();
                                self.set_transient(
                                    format!("Registered & started tray daemon ({})", self.config.hotkey),
                                    false,
                                );
                            }
                            Err(e) => self.set_transient(e, true),
                        }
                    }

                    if !self.confirm_uninstall {
                        let uninst_resp = ui.add_enabled(
                            self.installed,
                            egui::Button::new(
                                egui::RichText::new("Uninstall / Unregister").color(TEXT_MAIN),
                            )
                            .fill(BG_SURFACE)
                            .stroke(Stroke::new(1.0, BORDER_SUBTLE))
                            .corner_radius(CornerRadius::same(6)),
                        );
                        if self.installed {
                            if uninst_resp
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                            {
                                self.confirm_uninstall = true;
                            }
                        }
                    } else {
                        if ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new("Confirm Remove").strong().color(TEXT_MAIN),
                                )
                                .fill(DANGER_BG)
                                .corner_radius(CornerRadius::same(6)),
                            )
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            match uninstall_app() {
                                Ok(()) => {
                                    self.installed = false;
                                    self.confirm_uninstall = false;
                                    self.hotkey_status = HotkeyStatus::NotRunning;
                                    self.set_transient("Uninstalled shortcut, autostart, and config.", false);
                                }
                                Err(e) => self.set_transient(e, true),
                            }
                        }
                        if ui
                            .button("Cancel")
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            self.confirm_uninstall = false;
                        }
                    }
                });
            });

        ui.add_space(8.0);

        // 3. Eye-catching Keyboard Shortcuts Guide Card
        egui::Frame::new()
            .fill(BG_CARD)
            .stroke(Stroke::new(1.0, BORDER_SUBTLE))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(11.0)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    egui::RichText::new("Shortcuts & Controls")
                        .strong()
                        .size(13.5)
                        .color(TEXT_MAIN),
                );
                ui.add_space(6.0);

                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Launch Capture:").size(12.0).color(TEXT_MUTED));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(4.0, 0.0);
                        let hk = self.config.hotkey.clone();
                        Self::draw_keycaps_rtl(ui, &hk);
                    });
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Finish & Copy Image:").size(12.0).color(TEXT_MUTED));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(4.0, 0.0);
                        Self::draw_keycaps_rtl(ui, "Esc");
                    });
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Zoom Preview / Reset:").size(12.0).color(TEXT_MUTED));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(4.0, 0.0);
                        Self::draw_keycaps_rtl(ui, "Double-Click");
                        ui.label(egui::RichText::new("·").color(TEXT_MUTED));
                        Self::draw_keycaps_rtl(ui, "Ctrl+Scroll");
                    });
                });
            });

        ui.add_space(8.0);

        // 4. Quick Options
        egui::Frame::new()
            .fill(BG_CARD)
            .stroke(Stroke::new(1.0, BORDER_SUBTLE))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(11.0)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    egui::RichText::new("Capture Options")
                        .strong()
                        .size(13.5)
                        .color(TEXT_MAIN),
                );
                ui.add_space(6.0);
                ui.checkbox(&mut self.config.copy_clipboard, "Copy finished image to clipboard")
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                ui.checkbox(&mut self.config.auto_save, "Auto-save PNG to screenshots folder")
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                ui.checkbox(&mut self.config.dim_outside, "Dim outside the capture area")
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                ui.checkbox(&mut self.config.keep_static_sides, "Keep side panels that don't scroll")
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                ui.checkbox(
                    &mut self.config.open_folder_after_done,
                    "Open folder & select file after Done",
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            });
    }

    fn draw_settings_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        // Capture & Storage Settings
        egui::Frame::new()
            .fill(BG_CARD)
            .stroke(Stroke::new(1.0, BORDER_SUBTLE))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(14.0)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    egui::RichText::new("Shortcut & Output")
                        .strong()
                        .size(14.0)
                        .color(TEXT_MAIN),
                );
                ui.add_space(8.0);

                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Global Hotkey:").color(TEXT_MUTED));
                    let hk_label = if self.recording_hotkey {
                        "Press Ctrl/Alt/Shift + Key (Esc cancels)...".to_string()
                    } else {
                        self.config.hotkey.clone()
                    };
                    let btn = egui::Button::new(
                        egui::RichText::new(hk_label)
                            .strong()
                            .color(if self.recording_hotkey { ACCENT } else { TEXT_MAIN }),
                    )
                    .fill(BG_SURFACE)
                    .stroke(Stroke::new(
                        1.0,
                        if self.recording_hotkey { ACCENT } else { BORDER_SUBTLE },
                    ))
                    .corner_radius(CornerRadius::same(6));
                    if ui
                        .add(btn)
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        self.recording_hotkey = !self.recording_hotkey;
                    }
                });

                ui.add_space(8.0);
                ui.label(egui::RichText::new("Screenshots Folder:").color(TEXT_MUTED));
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.save_dir_input)
                            .desired_width(ui.available_width() - 140.0),
                    );
                    if ui
                        .button("Browse...")
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        let init = std::path::PathBuf::from(self.save_dir_input.trim());
                        if let Some(chosen) = pick_folder(&init) {
                            self.save_dir_input = chosen.to_string_lossy().into_owned();
                            self.config.save_dir = chosen;
                        }
                    }
                    if ui
                        .button("Open")
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        open_folder(std::path::Path::new(self.save_dir_input.trim()));
                    }
                });

                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Default Tolerance:").color(TEXT_MUTED));
                    ui.add(egui::Slider::new(&mut self.config.tolerance, 5..=50));
                });

                ui.add_space(8.0);
                ui.checkbox(
                    &mut self.config.run_in_background,
                    "Run instant hotkey daemon in system tray",
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand);
                ui.checkbox(
                    &mut self.config.start_on_login,
                    "Start tray daemon automatically on login",
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand);

                ui.add_space(10.0);
                if ui
                    .add(
                        egui::Button::new(
                            egui::RichText::new("Save Settings").strong().color(TEXT_MAIN),
                        )
                        .fill(ACCENT.gamma_multiply(0.45))
                        .stroke(Stroke::new(1.0, ACCENT))
                        .corner_radius(CornerRadius::same(6)),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    self.config.save_dir = std::path::PathBuf::from(self.save_dir_input.trim());
                    match self.config.save() {
                        Ok(()) => {
                            let _ = set_autostart(self.config.start_on_login);
                            if self.config.run_in_background {
                                ensure_daemon_running();
                                notify_daemon_reload();
                            } else {
                                notify_daemon_quit();
                            }
                            self.hotkey_status = query_hotkey_status();
                            self.set_transient("Settings saved.", false);
                        }
                        Err(e) => self.set_transient(e, true),
                    }
                }
            });

        ui.add_space(10.0);

        // Updates Settings Card
        egui::Frame::new()
            .fill(BG_CARD)
            .stroke(Stroke::new(1.0, BORDER_SUBTLE))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(14.0)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    egui::RichText::new("Updates (GitHub Releases)")
                        .strong()
                        .size(14.0)
                        .color(TEXT_MAIN),
                );
                ui.add_space(6.0);
                ui.checkbox(
                    &mut self.config.auto_check_updates,
                    "Automatically check for updates on startup",
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand);
                ui.add_space(8.0);

                let upd = self.update_state.lock().unwrap().clone();
                ui.horizontal(|ui| {
                    let busy = matches!(upd, UpdateUiState::Checking | UpdateUiState::Updating);
                    if ui
                        .add_enabled(
                            !busy,
                            egui::Button::new(
                                egui::RichText::new(if matches!(upd, UpdateUiState::Checking) {
                                    "Checking..."
                                } else {
                                    "Check for Updates"
                                })
                                .color(TEXT_MAIN),
                            )
                            .fill(BG_SURFACE)
                            .stroke(Stroke::new(1.0, BORDER_SUBTLE))
                            .corner_radius(CornerRadius::same(6)),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        self.trigger_manual_update_check(ctx);
                    }

                    match upd {
                        UpdateUiState::UpToDateChecked => {
                            ui.label(
                                egui::RichText::new(format!(
                                    "You're on the latest version (v{})",
                                    env!("CARGO_PKG_VERSION")
                                ))
                                .size(12.0)
                                .color(ACCENT),
                            );
                        }
                        UpdateUiState::Available(ref info) => {
                            ui.label(
                                egui::RichText::new(format!("{} available!", info.tag_name))
                                    .size(12.0)
                                    .strong()
                                    .color(Color32::from_rgb(185, 178, 255)),
                            );
                        }
                        UpdateUiState::Error(ref e) => {
                            ui.label(
                                egui::RichText::new(e)
                                    .size(11.5)
                                    .color(Color32::from_rgb(245, 130, 120)),
                            );
                        }
                        _ => {}
                    }
                });
            });
    }

    fn draw_about_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        // 1. Support & Donate Card (Ordered: elatel.ir first, then Iran Online, then Iran Card-to-Card)
        egui::Frame::new()
            .fill(BG_CARD)
            .stroke(Stroke::new(1.0, ACCENT.gamma_multiply(0.8)))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(14.0)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    egui::RichText::new("Support & Donate")
                        .strong()
                        .size(14.5)
                        .color(TEXT_MAIN),
                );
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new("Support ongoing development of LongScreenshot:")
                        .size(12.0)
                        .color(TEXT_MUTED),
                );
                ui.add_space(10.0);

                // #1 Global Crypto Wallets (elatel.ir)
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Crypto Wallets:").color(TEXT_MUTED));
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new("elatel.ir").strong().color(ACCENT),
                            )
                            .frame(false),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        open_url("https://elatel.ir");
                    }
                    ui.label(
                        egui::RichText::new("(wallet addresses inside)")
                            .size(11.0)
                            .color(TEXT_MUTED),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        self.copy_button(ui, ctx, "donate_wallets", "https://elatel.ir");
                    });
                });

                ui.add_space(4.0);

                // #2 Iran Online Gateway
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Online (Iran):").color(TEXT_MUTED));
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new("herminal.com/founder/donate").color(ACCENT),
                            )
                            .frame(false),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        open_url("https://herminal.com/founder/donate");
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        self.copy_button(
                            ui,
                            ctx,
                            "donate_online",
                            "https://herminal.com/founder/donate",
                        );
                    });
                });

                ui.add_space(4.0);

                // #3 Iran Card-to-Card
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Card (Iran):").color(TEXT_MUTED));
                    ui.label(
                        egui::RichText::new("6037-9919-2128-4166")
                            .monospace()
                            .strong()
                            .color(TEXT_MAIN),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        self.copy_button(ui, ctx, "donate_card", "6037991921284166");
                    });
                });
            });

        ui.add_space(10.0);

        // 2. Creator & Repository Card
        egui::Frame::new()
            .fill(BG_CARD)
            .stroke(Stroke::new(1.0, BORDER_SUBTLE))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(14.0)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    egui::RichText::new("Creator & Repository")
                        .strong()
                        .size(14.5)
                        .color(TEXT_MAIN),
                );
                ui.add_space(6.0);

                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Developer:").color(TEXT_MUTED));
                    ui.label(
                        egui::RichText::new("Hadi Akbarzadeh")
                            .strong()
                            .color(TEXT_MAIN),
                    );
                });

                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("GitHub Repo:").color(TEXT_MUTED));
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new("nabeghe/long-screenshot-desktop").color(ACCENT),
                            )
                            .frame(false),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        open_url(REPO_URL);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        self.copy_button(ui, ctx, "github_repo", REPO_URL);
                    });
                });

                for (label, display, url) in [
                    ("Personal Page:", "elatel.ir", "https://elatel.ir"),
                    ("Official Website:", "herminal.ir", "https://herminal.ir"),
                    ("Telegram Channel:", "@Herminal", "https://t.me/Herminal"),
                    ("X (Twitter):", "@ElsiomX", "https://x.com/ElsiomX"),
                ] {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(label).color(TEXT_MUTED));
                        if ui
                            .add(
                                egui::Button::new(egui::RichText::new(display).color(ACCENT))
                                    .frame(false),
                            )
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            open_url(url);
                        }
                    });
                }
            });

        ui.add_space(8.0);
        ui.label(
            egui::RichText::new(format!(
                "LongScreenshot v{}  ·  MIT License",
                env!("CARGO_PKG_VERSION")
            ))
            .size(11.5)
            .color(TEXT_MUTED),
        );
    }
}

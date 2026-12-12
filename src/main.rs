// Memory Saver — M1: tiny window, live consumed-RAM bar. No actions yet.
// Design reference: docs/mockups/mockups.html (state A).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eframe::egui;
use sysinfo::{MemoryRefreshKind, RefreshKind, System};

const GB: f64 = 1024.0 * 1024.0 * 1024.0;

struct AppState {
    used_gb: f64,
    total_gb: f64,
    last_refresh: std::time::Instant,
}

impl AppState {
    fn new() -> Self {
        let mut app = Self {
            used_gb: 0.0,
            total_gb: 0.0,
            last_refresh: std::time::Instant::now() - std::time::Duration::from_secs(1),
        };
        app.sample();
        app
    }

    fn sample(&mut self) {
        let sys = System::new_with_specifics(
            RefreshKind::nothing().with_memory(MemoryRefreshKind::nothing().with_ram()),
        );
        self.total_gb = sys.total_memory() as f64 / GB;
        self.used_gb = sys.used_memory() as f64 / GB;
        self.last_refresh = std::time::Instant::now();
    }
}

impl eframe::App for AppState {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.last_refresh.elapsed().as_secs_f64() >= 1.0 {
            self.sample();
        }

        // Dark charcoal theme matching the mockup.
        ctx.set_visuals({
            let mut v = egui::Visuals::dark();
            v.panel_fill = egui::Color32::from_rgb(0x1b, 0x1d, 0x22);
            v.window_fill = egui::Color32::from_rgb(0x1b, 0x1d, 0x22);
            v.extreme_bg_color = egui::Color32::from_rgb(0x2a, 0x2d, 0x34);
            v
        });

        egui::CentralPanel::default().show(ctx, |ui| {
            ui.add_space(6.0);
            ui.label(
                egui::RichText::new("MEMORY SAVER")
                    .small()
                    .color(egui::Color32::from_rgb(0x8b, 0x8f, 0x98))
                    .weak(),
            );
            ui.add_space(10.0);

            // Big number + "of X GB used"
            let frac = (self.used_gb / self.total_gb).clamp(0.0, 1.0) as f32;
            let bar_color = if frac < 0.6 {
                egui::Color32::from_rgb(0x3d, 0xdc, 0x84) // green
            } else if frac < 0.85 {
                egui::Color32::from_rgb(0xf0, 0xb4, 0x29) // amber
            } else {
                egui::Color32::from_rgb(0xef, 0x44, 0x44) // red
            };

            let avail = self.total_gb - self.used_gb;
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(format!("{:.1} GB", self.used_gb))
                        .size(34.0)
                        .strong()
                        .color(egui::Color32::WHITE),
                );
                ui.label(
                    egui::RichText::new(format!("of {:.0} GB used · {:.1} GB free", self.total_gb, avail))
                        .small()
                        .color(egui::Color32::from_rgb(0x8b, 0x8f, 0x98)),
                );
            });
            ui.add_space(12.0);

            // The bar
            let (rect, _) = ui.allocate_exact_size(
                egui::vec2(ui.available_width(), 12.0),
                egui::Sense::hover(),
            );
            ui.painter().rect_filled(rect, 6.0, egui::Color32::from_rgb(0x2a, 0x2d, 0x34));
            let fill = egui::Rect::from_min_size(
                rect.min,
                egui::vec2(rect.width() * frac, rect.height()),
            );
            ui.painter().rect_filled(fill, 6.0, bar_color);

            ui.add_space(16.0);

            // M1: button exists but is inert (M4 wires it).
            let btn = egui::Button::new(
                egui::RichText::new("Free up").size(15.0).strong().color(egui::Color32::WHITE),
            )
            .fill(egui::Color32::from_rgb(0x3b, 0x82, 0xf6))
            .min_size(egui::vec2(ui.available_width(), 40.0));
            let _ = ui.add(btn);

            ui.add_space(10.0);
            ui.label(
                egui::RichText::new("M1 preview · classification lands in M2")
                    .small()
                    .color(egui::Color32::from_rgb(0x6d, 0x72, 0x7c)),
            );
        });

        // Repaint once per second for the live number.
        ctx.request_repaint_after(std::time::Duration::from_millis(1000));
    }
}

fn main() -> eframe::Result {
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([360.0, 240.0])
            .with_resizable(false)
            .with_title("Memory Saver"),
        ..Default::default()
    };
    eframe::run_native(
        "Memory Saver",
        opts,
        Box::new(|_cc| Ok(Box::new(AppState::new()))),
    )
}

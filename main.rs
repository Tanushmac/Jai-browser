use eframe::egui;
use jai_browser_core::JaiBrowserApp;

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Jai Browser")
            .with_inner_size([1180.0, 760.0])
            .with_min_inner_size([360.0, 600.0]),
        ..Default::default()
    };

    eframe::run_native(
        "Jai Browser",
        options,
        Box::new(|_cc| Ok(Box::new(JaiBrowserApp::default()))),
    )
}

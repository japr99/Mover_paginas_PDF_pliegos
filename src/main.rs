fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([600.0, 430.0])
            .with_resizable(false), // La ventana original no era redimensionable
            ..Default::default()
    };
    eframe::run_native(
        "Mover Páginas de PDF",
        options,
        Box::new(|cc| Ok(Box::new(mover_paginas_2027::ui::MoverPaginasApp::new(cc)))),
    )
}

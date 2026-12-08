//! UI de Mover Páginas 2027 (egui), replicando la app original
//! ("Mover paginas Cortadas PDF.py", tkinter): selección de PDF, nombre
//! del documento, total de páginas, rango de inicio/fin, ejecución y
//! resultado.
//!
//! Tema: sigue el modo día/noche del sistema (modificable con el botón
//! "Tema: …"). El modo día usa una paleta de más contraste que la
//! standard de egui.

use crate::config::ThemeMode;
use crate::pdf;
use eframe::egui::{self, Widget};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::time::Instant;

enum UiEvent {
    Done(Result<String, String>),
}

pub struct MoverPaginasApp {
    file_path: Option<PathBuf>,
    num_pages: usize,
    inicio_input: String,
    fin_input: String,
    theme_mode: ThemeMode,
    /// Último valor de la apariencia del sistema (para modo Auto).
    system_dark: bool,
    /// Throttle de la detección del sistema (cada 500 ms).
    last_theme_check: Instant,
    processing: bool,
    rx: Option<Receiver<UiEvent>>,
    nombre_label: String,
    paginas_label: String,
    resultado_label: String,
}

impl MoverPaginasApp {
    pub fn new(_cc: &eframe::CreationContext) -> Self {
        Self {
            file_path: None,
            num_pages: 0,
            inicio_input: String::new(),
            fin_input: String::new(),
            // Siempre arranca en "Tema: sistema"; el botón solo cambia la
            // selección durante la sesión (no se persiste).
            theme_mode: ThemeMode::Auto,
            system_dark: system_is_dark(),
            last_theme_check: Instant::now(),
            processing: false,
            rx: None,
            nombre_label: String::new(),
            paginas_label: String::new(),
            resultado_label: String::new(),
        }
    }

    /// Tema efectivo: modo forzado o el del sistema (sondeado cada 500 ms).
    fn effective_dark(&mut self) -> bool {
        match self.theme_mode {
            ThemeMode::Light => false,
            ThemeMode::Dark => true,
            ThemeMode::Auto => {
                if self.last_theme_check.elapsed().as_millis() >= 500 {
                    self.system_dark = system_is_dark();
                    self.last_theme_check = Instant::now();
                }
                self.system_dark
            }
        }
    }

    /// "Selecciona un PDF": diálogo nativo + carga estructural del PDF
    /// (como el original: muestra nombre del documento y total de páginas).
    fn pick_pdf(&mut self) {
        let picked = rfd::FileDialog::new()
            .set_title("Selecciona un PDF")
            .add_filter("Archivos PDF", &["pdf"])
            .pick_file();
        let Some(path) = picked else { return };

        // Al cambiar de archivo se resetean los datos del anterior (los
        // campos de rango se conservan para no fastidiar al usuario).
        self.file_path = None;
        self.num_pages = 0;
        self.nombre_label = String::new();
        self.paginas_label = String::new();
        self.resultado_label = String::new();

        match pdf::load_document(&path) {
            Ok(doc) => {
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| path.display().to_string());
                self.nombre_label = format!("Nombre de documento:\n{}", name);
                self.num_pages = doc.pages.len();
                self.paginas_label = format!("Total páginas: {}", self.num_pages);
                self.file_path = Some(path);
            }
            Err(e) => {
                self.resultado_label = format!("Error al cargar el PDF: {}", e);
            }
        }
    }

    /// "Ejecutar": valida el rango (mensajes exactos del original) y lanza
    /// el movimiento en un hilo secundario.
    fn ejecutar(&mut self) {
        if self.processing {
            return;
        }
        let Some(path) = self.file_path.clone() else {
            // El original revienta aquí (índice fuera de rango); mejor un
            // mensaje claro.
            self.resultado_label = "Selecciona un PDF primero.".to_string();
            return;
        };

        // El original pone "Procesando PDF" ANTES de validar
        self.resultado_label = "Procesando PDF".to_string();
        let (inicio, fin) =
            match pdf::validar(&self.inicio_input, &self.fin_input, self.num_pages) {
                Ok(v) => v,
                Err(msg) => {
                    self.resultado_label = msg;
                    return;
                }
            };

        self.processing = true;
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let res = pdf::move_pages(&path, inicio, fin, |_done, _total| {
                // La app original no muestra contador de progreso.
            });
            let _ = tx.send(UiEvent::Done(res.map_err(|e| e.msg)));
        });
        self.rx = Some(rx);
    }
}

/// Modo día con más contraste que el default de egui: paneles grises,
/// área central blanca, controles blancos con borde definido y texto
/// oscuro fuerte.
fn light_visuals() -> egui::Visuals {
    let mut v = egui::Visuals::light();
    v.panel_fill = egui::Color32::from_gray(228);
    v.window_fill = egui::Color32::from_gray(248);
    v.extreme_bg_color = egui::Color32::from_gray(252);
    // Controles (botones, campos): blancos con borde gris definido
    v.widgets.inactive.bg_fill = egui::Color32::WHITE;
    v.widgets.inactive.weak_bg_fill = egui::Color32::from_gray(240);
    v.widgets.inactive.bg_stroke = egui::Stroke::new(1.0f32, egui::Color32::from_gray(130));
    v.widgets.inactive.fg_stroke = egui::Stroke::new(1.0f32, egui::Color32::from_gray(20));
    v.widgets.hovered.bg_fill = egui::Color32::from_gray(215);
    v.widgets.hovered.bg_stroke = egui::Stroke::new(1.0f32, egui::Color32::from_gray(70));
    v.widgets.hovered.fg_stroke = egui::Stroke::new(1.0f32, egui::Color32::from_gray(10));
    v.widgets.active.bg_fill = egui::Color32::from_gray(198);
    v.widgets.active.bg_stroke = egui::Stroke::new(1.0f32, egui::Color32::from_gray(50));
    v.widgets.active.fg_stroke = egui::Stroke::new(1.0f32, egui::Color32::BLACK);
    v
}

impl eframe::App for MoverPaginasApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Tema día/noche (del sistema o forzado)
        let dark = self.effective_dark();
        ctx.set_visuals(if dark {
            egui::Visuals::dark()
        } else {
            light_visuals()
        });
        // En modo Auto, repintar pronto por si el sistema cambió de tema
        if self.theme_mode == ThemeMode::Auto {
            ctx.request_repaint_after(std::time::Duration::from_millis(500));
        }

        // Drenar eventos del hilo de movimiento
        if let Some(rx) = self.rx.take() {
            let mut finished = false;
            while let Ok(ev) = rx.try_recv() {
                match ev {
                    UiEvent::Done(res) => {
                        self.processing = false;
                        finished = true;
                        self.resultado_label = match res {
                            Ok(path) => format!("Se ha creado el nuevo archivo PDF:\n{}", path),
                            Err(e) => e,
                        };
                    }
                }
            }
            if !finished {
                self.rx = Some(rx);
            }
            if self.processing {
                ctx.request_repaint();
            }
        }

        // Panel superior: conmutador de tema (a la derecha)
        egui::TopBottomPanel::top("top_panel").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button(self.theme_mode.label()).clicked() {
                        self.theme_mode = self.theme_mode.next();
                    }
                });
            });
        });

        // Panel inferior: firma abajo a la izquierda y versión abajo a la
        // derecha.
        egui::TopBottomPanel::bottom("bottom_panel").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("JAPR - 2027").small());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(egui::RichText::new("v2.0").small());
                });
            });
        });

        // Contenido central (fondo blanco en modo día)
        let central_fill = if dark {
            egui::Visuals::dark().panel_fill
        } else {
            egui::Color32::from_gray(250)
        };
        egui::CentralPanel::default()
            .frame(
                egui::Frame::central_panel(&ctx.style())
                    .fill(central_fill)
                    .inner_margin(12.0),
            )
            .show(ctx, |ui| {
                // Columna única centrada (OJO: nada de horizontal_centered,
                // que reserva TODA la altura restante y rompe el espaciado).
                ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
                    ui.add_space(6.0);

                    if ui.button("Selecciona un PDF").clicked() {
                        self.pick_pdf();
                    }
                    ui.add_space(10.0);

                    // Nombre del documento y total de páginas (solo si hay
                    // archivo cargado; evita huecos fantasma)
                    if !self.nombre_label.is_empty() {
                        let nombre = self.nombre_label.clone();
                        ui.add(egui::Label::new(egui::RichText::new(nombre)).wrap());
                        ui.add_space(6.0);
                        let paginas = self.paginas_label.clone();
                        ui.label(&paginas);
                    }
                    ui.add_space(12.0);

                    // Campos del rango (como el original: etiqueta encima,
                    // campo debajo, centrados)
                    ui.label("Página de Inicio:");
                    ui.add_space(2.0);
                    let mut inicio = self.inicio_input.clone();
                    if egui::TextEdit::singleline(&mut inicio)
                        .desired_width(150.0)
                        .ui(ui)
                        .changed()
                    {
                        self.inicio_input = inicio;
                    }
                    ui.add_space(8.0);

                    ui.label("Página Final (múltiplo de 4):");
                    ui.add_space(2.0);
                    let mut fin = self.fin_input.clone();
                    if egui::TextEdit::singleline(&mut fin)
                        .desired_width(150.0)
                        .ui(ui)
                        .changed()
                    {
                        self.fin_input = fin;
                    }
                    ui.add_space(14.0);

                    let ejecutar =
                        ui.add_enabled(!self.processing, egui::Button::new("Ejecutar"));
                    if ejecutar.clicked() {
                        self.ejecutar();
                    }

                    // Resultado: tarjeta con la ruta COMPLETA (wrap, sin
                    // truncar). Ancho fijo medido (galley con wrap) +
                    // relleno simétrico: el Frame de egui dentro de la
                    // columna centrada se desplazaba y desalineaba los
                    // márgenes izq/der.
                    if !self.resultado_label.is_empty() {
                        ui.add_space(8.0);
                        let proceso = self.resultado_label.clone();
                        let avail = ui.available_width();
                        let gal = egui::WidgetText::from(proceso.as_str()).into_galley(
                            ui,
                            Some(egui::TextWrapMode::Wrap),
                            (avail - 48.0).min(640.0),
                            egui::TextStyle::Body,
                        );
                        let card_inner_w = gal.size().x;
                        let card_w = card_inner_w + 18.0; // inner margin 8*2 + stroke
                        let pad = ((avail - card_w) / 2.0).max(0.0);
                        ui.horizontal(|ui| {
                            ui.add_space(pad);
                            egui::Frame::group(ui.style())
                                .inner_margin(egui::Margin::same(8.0))
                                .show(ui, |ui| {
                                    ui.set_width(card_inner_w);
                                    ui.add(
                                        egui::Label::new(egui::RichText::new(&proceso)).wrap(),
                                    );
                                });
                            ui.add_space(pad);
                        });
                    }
                });
            });
    }
}

/// ¿El sistema está en modo noche?
fn system_is_dark() -> bool {
    matches!(dark_light::detect(), dark_light::Mode::Dark)
}

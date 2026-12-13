//! UI de Mover Páginas 2027 (egui) — mismo diseño monocromo que ScaleTools:
//! título grande, secciones con cabeceras grises en MAYÚSCULAS, divisores
//! finos de 1px, controles de 52px, zona de resultado de altura fija (el
//! botón «Ejecutar» nunca se mueve) y pie de firma centrado.
//!
//! Tema: sigue el modo día/noche del sistema (modificable con el botón
//! "Tema: …"). El modo día usa una paleta monocroma de más contraste que la
//! standard de egui.
//!
//! Windows: tipografía más grande (módulo `font`): en PC el texto calibrado
//! en macOS queda pequeño para los controles de 52px. En macOS todos los
//! valores conservan sus originales (la apariencia de Mac no se toca).

use crate::config::ThemeMode;
use crate::pdf;
use eframe::egui;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::time::Instant;

/// Altura de los controles (botones y campos), igual a ScaleTools.
const CONTROL_H: f32 = 52.0;
/// Tipografía y medidas de control SOLO en Windows: el diseño se calibró en
/// macOS Retina y en PC el texto queda pequeño para los controles de 52px.
/// En macOS el módulo conserva los valores originales de ScaleTools (la
/// apariencia de Mac no se toca).
#[cfg(target_os = "windows")]
mod font {
    pub const TITLE: f32 = 32.0;
    /// Tamaño de letra del cuerpo (botones, campos, info y resultado):
    /// igual al del botón «Tema:» (SMALL) que es el que se ve bien en PC.
    pub const BODY: f32 = 16.0;
    pub const SMALL: f32 = 16.0;
    pub const HEADER: f32 = 22.0;
    /// Texto de resultado tras procesar (mismo cuerpo que lo demás).
    pub const RESULT: f32 = 16.0;
    pub const RESULT_ERR: f32 = 16.0;
    /// Altura FIJA de la zona de resultado (hasta 3 líneas de RESULT).
    pub const RESULT_H: f32 = 96.0;
    /// Altura FIJA del bloque de info (3 líneas de BODY).
    pub const INFO_H: f32 = 76.0;
    /// Reserva bajo «Ejecutar» para el pie de firma.
    pub const FOOT_RESERVE: f32 = 30.0;
    /// Margen vertical de los campos para centrar BODY en 52px.
    pub const FIELD_MARGIN_V: f32 = 14.0;
}
#[cfg(not(target_os = "windows"))]
mod font {
    pub const TITLE: f32 = 28.0;
    pub const BODY: f32 = 18.0;
    pub const SMALL: f32 = 12.0;
    pub const HEADER: f32 = 18.0;
    pub const RESULT: f32 = 24.0;
    pub const RESULT_ERR: f32 = 18.0;
    pub const RESULT_H: f32 = 124.0;
    pub const INFO_H: f32 = 84.0;
    pub const FOOT_RESERVE: f32 = 25.0;
    pub const FIELD_MARGIN_V: f32 = 14.0;
}
/// Altura FIJA de la zona de resultado: «Procesando PDF» y el mensaje final
/// («Se ha creado el nuevo archivo PDF: <ruta larga>») pueden ocupar varias
/// líneas con nombres enormes. El botón «Ejecutar» no se mueve.
const RESULT_H: f32 = font::RESULT_H;
/// Altura FIJA del bloque de info bajo «Seleccionar PDF» (hasta 3 líneas:
/// nombre del documento y total de páginas): cargar o no el PDF no mueve
/// nada debajo.
const INFO_H: f32 = font::INFO_H;
/// Gris de las cabeceras de sección (#8a8a8a de ScaleTools).
const HEADER_GRAY: egui::Color32 = egui::Color32::from_rgb(0x8a, 0x8a, 0x8a);
/// Gris del pie de firma (#888888 de ScaleTools).
const FOOT_GRAY: egui::Color32 = egui::Color32::from_rgb(0x88, 0x88, 0x88);
/// Color del divisor: 1px gris al 40% (#80808066 de ScaleTools).
fn divider_color() -> egui::Color32 {
    egui::Color32::from_rgba_unmultiplied(0x80, 0x80, 0x80, 0x66)
}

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
    pub fn new(cc: &eframe::CreationContext) -> Self {
        // Tipografía y formas, escala de ScaleTools (cuerpo/botones 18px y
        // pie 12px en macOS; en Windows cuerpo 16px = pie, ver `font`),
        // esquinas redondeadas 6px.
        // OJO: en egui 0.29 hay un estilo para el tema oscuro y otro para el
        // claro (`dark_style`/`light_style`); `style_mut` solo tocaba el del
        // tema activo al arrancar y, al detectar Windows el tema claro, la UI
        // se quedaba con los tamaños por defecto de egui (letra 14px).
        // `all_styles_mut` aplica los cambios a AMBOS.
        cc.egui_ctx.all_styles_mut(|style| {
            style.text_styles = vec![
                (
                    egui::TextStyle::Heading,
                    egui::FontId::new(font::TITLE, egui::FontFamily::Proportional),
                ),
                (
                    egui::TextStyle::Body,
                    egui::FontId::new(font::BODY, egui::FontFamily::Proportional),
                ),
                (
                    egui::TextStyle::Button,
                    egui::FontId::new(font::BODY, egui::FontFamily::Proportional),
                ),
                (
                    egui::TextStyle::Monospace,
                    egui::FontId::new(font::BODY, egui::FontFamily::Monospace),
                ),
                (
                    egui::TextStyle::Small,
                    egui::FontId::new(font::SMALL, egui::FontFamily::Proportional),
                ),
            ]
            .into_iter()
            .collect();
            style.spacing.item_spacing = egui::vec2(8.0, 5.0);
            let rounding = egui::Rounding::same(6.0);
            style.visuals.widgets.inactive.rounding = rounding;
            style.visuals.widgets.hovered.rounding = rounding;
            style.visuals.widgets.active.rounding = rounding;
            style.visuals.widgets.noninteractive.rounding = rounding;
        });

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

    /// "Seleccionar PDF": diálogo nativo + carga estructural del PDF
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

/// Modo día monocromo (idioma visual de ScaleTools): fondo blanco, controles
/// blancos con borde gris definido y texto oscuro fuerte.
fn light_visuals() -> egui::Visuals {
    let mut v = egui::Visuals::light();
    v.window_fill = egui::Color32::WHITE;
    v.extreme_bg_color = egui::Color32::WHITE;
    // Controles (botones, campos): blancos con borde gris definido
    v.widgets.inactive.bg_fill = egui::Color32::WHITE;
    v.widgets.inactive.weak_bg_fill = egui::Color32::from_gray(248);
    v.widgets.inactive.bg_stroke = egui::Stroke::new(1.0f32, egui::Color32::from_gray(130));
    v.widgets.inactive.fg_stroke = egui::Stroke::new(1.0f32, egui::Color32::from_gray(20));
    v.widgets.hovered.bg_fill = egui::Color32::from_gray(236);
    v.widgets.hovered.bg_stroke = egui::Stroke::new(1.0f32, egui::Color32::from_gray(70));
    v.widgets.hovered.fg_stroke = egui::Stroke::new(1.0f32, egui::Color32::from_gray(10));
    v.widgets.active.bg_fill = egui::Color32::from_gray(222);
    v.widgets.active.bg_stroke = egui::Stroke::new(1.0f32, egui::Color32::from_gray(50));
    v.widgets.active.fg_stroke = egui::Stroke::new(1.0f32, egui::Color32::BLACK);
    v
}

/// Cabecera de sección: semibold gris #8a8a8a (estilo ScaleTools); 18px en
/// macOS y 22px en Windows (`font::HEADER`).
fn section_header(ui: &mut egui::Ui, text: &str) {
    ui.add(egui::Label::new(
        egui::RichText::new(text.to_uppercase())
            .size(font::HEADER)
            .strong()
            .color(HEADER_GRAY),
    ));
}

/// Divisor de sección: línea 1px gris al 40% con 2px de aire a cada lado
/// (equivalente a los `Rectangle` de `app.slint` de ScaleTools).
fn divider(ui: &mut egui::Ui) {
    ui.add_space(8.0);
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), egui::Sense::hover());
    ui.painter()
        .hline(rect.x_range(), rect.center().y, egui::Stroke::new(1.0_f32, divider_color()));
    ui.add_space(8.0);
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

        // Drenar eventos del hilo de movimiento (sacar el receiver para no
        // pelear con el borrow de self dentro del bucle)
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

        // Contenido: una sola columna (mismo esquema que `app.slint` de
        // ScaleTools: título, secciones con divisores, aire flexible antes
        // de la acción y pie centrado).
        let central_fill = if dark {
            egui::Visuals::dark().panel_fill
        } else {
            egui::Color32::WHITE
        };
        egui::CentralPanel::default()
            .frame(
                egui::Frame::central_panel(&ctx.style())
                    .fill(central_fill)
                    .inner_margin(16.0),
            )
            .show(ctx, |ui| {
                // Columna única: los widgets directos se centran en X.
                ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
                    // Conmutador de tema: pequeño y discreto, arriba a la
                    // derecha (fuera del idioma visual, solo funcionalidad).
                    ui.horizontal(|ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let label = self.theme_mode.label();
                            // Chip con el estilo normal de botón (borde y
                            // relleno) para que se reconozca como botón.
                            if ui
                                .add(
                                    egui::Button::new(
                                        egui::RichText::new(label)
                                            .size(font::SMALL)
                                            .color(FOOT_GRAY),
                                    ),
                                )
                                .clicked()
                            {
                                self.theme_mode = self.theme_mode.next();
                            }
                        });
                    });

                    // ── Título ─────────────────────────────────────
                    ui.add_space(4.0);
                    ui.add(egui::Label::new(
                        egui::RichText::new("Mover Páginas").size(font::TITLE).strong(),
                    ));
                    ui.add_space(10.0); // aire antes de la primera línea
                    divider(ui);

                    // ── Archivo ────────────────────────────────────
                    section_header(ui, "Archivo");
                    let w = ui.available_width();
                    if ui
                        .add_sized([w, CONTROL_H], egui::Button::new("Seleccionar PDF"))
                        .clicked()
                    {
                        self.pick_pdf();
                    }
                    // Bloque de info con altura FIJA: nombre del documento
                    // y total de páginas. Cargar o no el PDF no mueve nada
                    // debajo.
                    let nombre = self.nombre_label.clone();
                    let paginas = self.paginas_label.clone();
                    let frame = egui::Frame::none().show(ui, |ui| {
                        // Nombre de documento (centrado, con wrap)
                        if !nombre.is_empty() {
                            ui.add(egui::Label::new(egui::RichText::new(&nombre).strong()).wrap());
                        }
                        // Total de páginas: solo si hay datos (evita huecos
                        // fantasma)
                        if !paginas.is_empty() {
                            ui.label(&paginas);
                        }
                    });
                    let used = frame.response.rect.height();
                    if used < INFO_H {
                        ui.add_space(INFO_H - used);
                    }

                    divider(ui);

                    // ── Rango ──────────────────────────────────────
                    section_header(ui, "Rango");
                    // Campos más estrechos que la ventana: añadidos DIRECTO
                    // a la columna, que los centra (Align::Center). El
                    // truco previo de relleno simétrico (`add_space(pad)`
                    // dentro de un `horizontal`) hacía que egui expandiera
                    // el `max_rect` de la columna cuando la fila no encajaba
                    // exacto, desplazando a la derecha todo lo de debajo.
                    let field_w = 240.0_f32.min(ui.available_width());
                    // Valor y hint centrados verticalmente dentro de los
                    // 52px (margen superior ≈ (52 - alto de línea)/2; por
                    // plataforma, ver `font::FIELD_MARGIN_V`).
                    let mut inicio = self.inicio_input.clone();
                    let resp = ui.add_sized(
                        [field_w, CONTROL_H],
                        egui::TextEdit::singleline(&mut inicio)
                            .hint_text("Página de inicio")
                            .margin(egui::Margin::symmetric(8.0, font::FIELD_MARGIN_V)),
                    );
                    if resp.changed() {
                        self.inicio_input = inicio;
                    }
                    ui.add_space(8.0);
                    let mut fin = self.fin_input.clone();
                    let resp = ui.add_sized(
                        [field_w, CONTROL_H],
                        egui::TextEdit::singleline(&mut fin)
                            .hint_text("Página final (múltiplo de 4)")
                            .margin(egui::Margin::symmetric(8.0, font::FIELD_MARGIN_V)),
                    );
                    if resp.changed() {
                        self.fin_input = fin;
                    }

                    divider(ui);

                    // ── Resultado ──────────────────────────────────
                    // Altura FIJA: el área siempre ocupa su hueco (aunque
                    // esté vacía); así el botón «Ejecutar» no se mueve al
                    // procesar.
                    section_header(ui, "Resultado");
                    let proceso = self.resultado_label.clone();
                    let frame = egui::Frame::none().show(ui, |ui| {
                        if !proceso.is_empty() {
                            // Éxitos mayores (caben siempre); el resto
                            // (procesando y errores) algo menores.
                            let size = if proceso.starts_with("Se ha creado") {
                                font::RESULT
                            } else {
                                font::RESULT_ERR
                            };
                            ui.add(
                                egui::Label::new(egui::RichText::new(&proceso).size(size)).wrap(),
                            );
                        }
                    });
                    let used_h = frame.response.rect.height();
                    if used_h < RESULT_H {
                        ui.add_space(RESULT_H - used_h);
                    }

                    // Aire antes de la acción (reparte lo que sobre). Se
                    // reserva el alto del botón «Ejecutar» + el pie para que
                    // el pie nunca quede recortado por la ventana.
                    let reserve = CONTROL_H + font::FOOT_RESERVE;
                    let aire = (ui.available_size().y - reserve).max(0.0);
                    ui.add_space(aire);

                    // ── Acción y pie ───────────────────────────────
                    // Se añade DIRECTO a la columna (mismo camino que
                    // «Seleccionar PDF», que sí centraba): `add_enabled_ui`
                    // creaba un `scope` con una UI hija que no heredaba el
                    // centrado de la columna y desplazaba el botón ~14px a la
                    // derecha. Mientras procesa: sin click y texto en gris.
                    let label_ejecutar = if self.processing {
                        egui::RichText::new("Ejecutar").color(egui::Color32::GRAY)
                    } else {
                        egui::RichText::new("Ejecutar")
                    };
                    let resp = ui.add_sized([w, CONTROL_H], egui::Button::new(label_ejecutar));
                    if !self.processing && resp.clicked() {
                        self.ejecutar();
                    }
                    ui.add(egui::Label::new(
                        egui::RichText::new("JAPR 2027 - Version 2.1")
                            .size(font::SMALL)
                            .color(FOOT_GRAY),
                    ));
                });
            });
    }
}

/// ¿El sistema está en modo noche?
fn system_is_dark() -> bool {
    matches!(dark_light::detect(), dark_light::Mode::Dark)
}
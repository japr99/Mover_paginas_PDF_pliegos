//! Selección de tema día/noche de la UI.
//!
//! La app siempre arranca en "Tema: sistema" (sigue la apariencia de macOS,
//! sondeada cada 500 ms). El botón del panel superior cicla el modo solo
//! durante la sesión; no se persiste.

/// Selección de tema: seguir al sistema o forzado.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeMode {
    /// Sigue el modo día/noche del sistema (default, y único al arrancar).
    Auto,
    Light,
    Dark,
}

impl ThemeMode {
    /// Cycle: sistema -> día -> noche -> sistema.
    pub fn next(self) -> Self {
        match self {
            ThemeMode::Auto => ThemeMode::Light,
            ThemeMode::Light => ThemeMode::Dark,
            ThemeMode::Dark => ThemeMode::Auto,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ThemeMode::Auto => "Tema: sistema",
            ThemeMode::Light => "Tema: día",
            ThemeMode::Dark => "Tema: noche",
        }
    }
}
//! Script de compilación: en Windows incrusta `icono.ico` en el .exe
//! (icono en la barra de tareas y en el Explorador). En macOS no hace nada.

fn main() {
    #[cfg(windows)]
    {
        let mut res = winres::WindowsResource::new();
        res.set_icon("icono.ico");
        if let Err(e) = res.compile() {
            // No bloquea la compilación: sin icono el exe sigue funcionando.
            println!("cargo:warning=no se pudo incrustar el icono: {e}");
        }
    }
}

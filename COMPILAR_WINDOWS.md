# Compilar "Mover paginas Cortadas 2027" en Windows 11

Esta carpeta es multiplataforma: el mismo código compila en macOS (con
`build_app.sh`) y en Windows (con este procedimiento). El `.exe` resultante
es autónomo: no necesita instalador ni carpeta de instalación.

## 1. Instalar Rust (una sola vez)

- Opción A: <https://rustup.rs> → descarga `rustup-init.exe` y ejecútalo.
- Opción B: `winget install Rustlang.Rustup`

Cierra y reabre la terminal después de instalar.

## 2. Copiar el proyecto

Copia esta carpeta al PC (p. ej. `C:\proyectos_rust\mover_paginas_2027`).
Debe incluir: `src/`, `tests/`, `build.rs`, `Cargo.toml`, `Cargo.lock`,
`icono.ico` (se incrusta en el exe, no hace falta copiar el `.icns`) y
`build.ps1`.

## 3. Compilar

Abre PowerShell en la carpeta y ejecuta:

    cargo build --release

o directamente:

    .\build.ps1

El binario queda en `target\release\mover_paginas_2027.exe`
(`build.ps1` deja además una copia renombrada a `Mover paginas Cortadas 2027.exe`).

## 4. Ejecutar

Doble clic en el exe.

- Si Windows muestra SmartScreen ("Protege tu PC"): **Más información →
  Ejecutar igualmente**. El exe no está firmado; es normal en apps
  personales.
- El resultado se guarda **en la misma carpeta que el PDF original**, con
  el nombre `<nombre>_movido.pdf` (igual que la app macOS; a diferencia del
  cortador, aquí NO se usa el Escritorio).
- La apariencia (claro/oscuro) sigue la configuración del sistema Windows;
  el botón "Tema" fuerza día/noche solo durante la sesión.

## Comprobaciones rápidas en el PC

1. `cargo test` → los 8 tests son sintéticos (no necesitan ningún PDF del
   disco) y deben pasar todos.
2. Abrir un PDF de 4+ páginas, rango múltiplo de 4 (p. ej. 1 y 4), y
   comprobar que el `_movido.pdf` aparece junto al original con las
   páginas reordenadas en grupos (a,b,c,d) → (a,d,b,c).
3. Verificar el icono en la barra de tareas y el modo oscuro del sistema.

## Actualizar Rust / limpiar

    rustup update
    cargo clean
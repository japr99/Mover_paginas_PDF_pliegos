# Mover Páginas Cortadas 2027

Aplicación de escritorio en **Rust** (egui/eframe) que reordena las páginas
de un PDF en grupos de cuatro —el patrón `(a, b, c, d) → (a, d, b, c)` usado
al preparar pliegos— sin modificar el contenido del documento.

Port Rust de una herramienta original en Python/tkinter + PyPDF2
(**Mover Páginas Cortadas**), con la misma lógica, los mismos mensajes de
validación y el mismo comportamiento de salida.

## Qué hace

1. Selecciona un PDF.
2. Indica un rango `[inicio, fin]` (1-based, inclusivo) cuyo tamaño sea
   múltiplo de 4.
3. Reordena cada grupo de 4 páginas del rango: `(a, b, c, d) → (a, d, b, c)`.
4. Guarda el resultado como `<nombre>_movido.pdf` **en la misma carpeta que
   el PDF original**.

### El contenido del PDF nunca se toca

Solo se reconstruye el árbol `/Pages` con las páginas en el nuevo orden.
Streams, imágenes, fuentes, perfiles ICC, metadatos XMP, etc. se copian
**verbatim, byte a byte**, incluidos los objetos dentro de ObjStm y los
xref streams. El PDF de entrada no se modifica jamás.

Los PDFs **cifrados** se rechazan con un mensaje claro:
`PDF cifrado: no es compatible con esta aplicación`.

### Validaciones (mensajes idénticos a la versión original)

| Caso | Mensaje |
|---|---|
| Inicio/fin no enteros | `Los valores de inicio y fin deben ser números enteros válidos.` |
| Fin fuera del documento | `El rango especificado es inválido.` |
| Inicio ≥ fin | `El valor de inicio debe ser menor que el valor de fin.` |
| Rango no múltiplo de 4 | `El rango especificado debe ser múltiplo de cuatro.` |

## Compilar

### macOS (app universal: Apple Silicon + Intel)

```bash
./build_app.sh
```

Genera `Mover paginas Cortadas 2027.app` (firmada ad-hoc) en la carpeta del
proyecto. La ventana es de 600×430 y el tema (claro/oscuro) sigue la
configuración del sistema.

### Windows 11

```powershell
.\build.ps1        # o a mano: cargo build --release
```

El binario queda en `target\release\mover_paginas_2027.exe` y `build.ps1`
deja una copia como `Mover paginas Cortadas 2027.exe`. Guía completa en
[`COMPILAR_WINDOWS.md`](COMPILAR_WINDOWS.md).

### Instalador de Windows (Inno Setup)

```powershell
.\build_instalador.ps1
```

Genera `dist-installers\Mover_Paginas_Cortadas_2027_<version>_Win_x64_Installer.exe`
(Inno Setup 6; la versión se lee de `Cargo.toml`). Instala en
`C:\Archivos de programa` y crea el acceso directo en el Escritorio
(marcado por defecto) más el del menú Inicio. El exe no está firmado:
SmartScreen puede avisar ("Más información → Ejecutar igualmente").

## Tests

```bash
cargo test --release
```

8 tests de integración, todos **sintéticos** (no necesitan ningún PDF del
disco): paridad del algoritmo con el original Python (20 casos), mensajes de
validación exactos, nomenclatura `_movido`, documento de 12 páginas con
herencia de propiedades (Rotate, MediaBox…), PDF con ObjStm + xref stream,
rechazo de rangos inválidos y error legible ante PDF corrupto.

## Estructura

```
src/
├── main.rs          # arranque (eframe)
├── lib.rs
├── config.rs        # persistencia del tema
├── ui.rs            # interfaz egui ( hilo de trabajo + mpsc )
└── pdf/
    ├── parse.rs     # parser de PDF streaming (xref, ObjStm, diccionarios)
    └── mover.rs     # motor de reordenación + escritura verbatim
tests/
└── integration.rs   # 8 tests de integración
```

## Detalles técnicos

- Escritura **atómica**: archivo `.part` + rename al destino.
- Uso de memoria acotado (streaming, sin cargar el PDF entero).
- Dependencias: `eframe`/`egui` 0.29 (glow), `rfd`, `flate2`, `dark-light`.
- Versión: **2.0.0** · pie de la app: `JAPR - 2027` · `v2.0`.

---

**JAPR - 2027** · v2.0
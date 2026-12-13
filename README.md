# Mover Páginas Cortadas 2027

## Aplicación para Artes Gráficas

Aplicación de escritorio en **Rust** (egui/eframe) que reordena las páginas
de un PDF en grupos de cuatro —el patrón `(a, b, c, d) → (a, d, b, c)` usado
al preparar pliegos— sin modificar el contenido del documento.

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

### Validaciones (mensajes exactos)

| Caso | Mensaje |
|---|---|
| Inicio/fin no enteros | `Los valores de inicio y fin deben ser números enteros válidos.` |
| Fin fuera del documento | `El rango especificado es inválido.` |
| Inicio ≥ fin | `El valor de inicio debe ser menor que el valor de fin.` |
| Rango no múltiplo de 4 | `El rango especificado debe ser múltiplo de cuatro.` |

## ¿Para qué se usa? Ejemplo real: cuadernillo de 16 páginas

En artes gráficas los trazados grandes se imprimen en **offset** sobre
pliegos de gran formato (p. ej. 640×450 mm). Para validarlos en **máquinas
digitales** —que no admiten ese tamaño— el pliego se **parte por la mitad**.
El corte es un **recorte**: el PDF de arte **nunca se modifica**.

El problema aparece al imprimir las mitades. Cada cara del pliego da dos
páginas al cortarla, y en la secuencia del PDF las páginas contiguas
pertenecen a la **misma cara**. En la digital, esas páginas contiguas no
corresponden entre sí cuando se vuelven a emparejar las mitades cortadas.

Aquí entra **Mover Páginas 2027**: reordena el rango en grupos de cuatro,
`(a, b, c, d) → (a, d, b, c)`, de modo que las páginas contiguas de la
impresora vuelven a corresponder. El PDF de arte y las cajas de página
(MediaBox, recortes) se copian intactas: solo cambia el orden del árbol de
páginas.

En el ejemplo se usan los esquemas de imposición de las dos caras
(**Cara A / Cara B**) de un cuadernillo de 16 páginas; en producción son
los pliegos reales.

### 1. El original: las dos caras del cuadernillo

La línea roja punteada (añadida solo para la explicación) marca dónde se
parte cada cara por la mitad.

![Imposición de las caras A y B de un cuadernillo de 16 páginas](docs/ejemplo_1_original.jpg)

### 2. Partidas por la mitad — con *Cortar PDF 2027* o software externo

Cada cara queda partida en mitades izquierda y derecha: cuatro páginas
listas para la digital. Obsérvese que los pares contiguos (1-2, 3-4) son
las dos mitades de una **misma cara**: así llegaban al PDF, y así no
cuadran en la impresora.

| Página | Contenido |
|---|---|
| 1 | Cara A · mitad izquierda |
| 2 | Cara A · mitad derecha |
| 3 | Cara B · mitad izquierda |
| 4 | Cara B · mitad derecha |

![Las dos caras partidas en cuatro mitades](docs/ejemplo_2_cortado.jpg)

### 3. Reordenadas con *Mover Páginas 2027* (rango 1–4)

El grupo `(1, 2, 3, 4)` se aplica como `(1, 4, 2, 3)`: ahora cada par
contiguo combina mitades de **caras distintas** y las mitades cortadas
vuelven a encajar.

| Antes (cortado) | Después (movido) |
|---|---|
| 1 Cara A·izq — 2 Cara A·der — 3 Cara B·izq — 4 Cara B·der | 1 Cara A·izq — 2 Cara B·der — 3 Cara A·der — 4 Cara B·izq |

![Las cuatro mitades reordenadas](docs/ejemplo_3_movido.jpg)

Ya ordenadas, estas páginas se pueden imprimir en su impresora digital de
**cara y dorso**. Si la impresora no admite impresión a dos caras, se
imprimen primero las páginas **pares**, se voltea el papel y se imprimen
las **impares**; después las páginas se pueden **pegar** para recomponer
el pliego final.

> El corte del paso 2 puede hacerse con **Cortar PDF 2027** o con cualquier
> software externo; lo que importa es que cada mitad quede como página
> independiente. Mover Páginas 2027 solo reordena: no recorta, no
> redimensiona y no reescribe el contenido.

## Compilar

### macOS (app universal: Apple Silicon + Intel)

```bash
./build_app.sh
```

Genera `Mover paginas Cortadas 2027.app` (firmada ad-hoc) en la carpeta del
proyecto. La ventana es de 520×740 (no redimensionable), la interfaz sigue el
lenguaje visual de ScaleTools (secciones con cabeceras grises, controles de
52 px y pie de versión) y el tema (claro/oscuro) sigue la configuración del
sistema.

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
disco): 20 casos de verificación del algoritmo de reordenación, mensajes de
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
docs/
└── *.jpg            # imágenes del ejemplo del README
```

## Detalles técnicos

- Escritura **atómica**: archivo `.part` + rename al destino.
- Uso de memoria acotado (streaming, sin cargar el PDF entero).
- Dependencias: `eframe`/`egui` 0.29 (glow), `rfd`, `flate2`, `dark-light`.
- Versión: **2.1.0** · pie de la app: `JAPR 2027 - Version 2.1`.

---

**JAPR - 2027** · v2.1 · Licencia: MIT
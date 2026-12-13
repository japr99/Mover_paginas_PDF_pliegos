# TAREA: build de Windows + instalador + release (agente de PC)

Objetivo: compilar la app en Windows, generar el instalador Inno Setup y
**adjuntarlo a la release existente `v2.1.0`** del repo
<https://github.com/japr99/Mover_paginas_PDF_pliegos>. **No crear releases
ni tags nuevos.**

El DMG de macOS ya está publicado en esa release (generado en Mac con
`./build_app.sh` + `hdiutil`:
`Mover_Paginas_Cortadas_2027_2.1.0_macOS_Universal.dmg`); en Windows solo
falta el instalador.

## Requisitos previos

- `git` y Rust (rustup) instalados.
- GitHub CLI autenticado como `japr99`: comprobar con `gh auth status`.
- Inno Setup 6: no hace falta instalarlo a mano; `build_instalador.ps1`
  lo localiza e, si falta, lo instala con winget.
- PowerShell (5 o 7) abierto en la raíz del proyecto.

## Pasos

### 1. Sincronizar el repo

Si el repo aún no está clonado:

    git clone https://github.com/japr99/Mover_paginas_PDF_pliegos.git
    cd Mover_paginas_PDF_pliegos

Si ya estaba clonado:

    git pull --rebase origin main

Comprobar que el HEAD contiene el rediseño de UI v2.1.0:

    git log --oneline -3     # debe incluir el commit "v2.1.0: UI rediseñada..."

**Ojo:** ese commit incluye la calibración de tipografía por plataforma
(módulo `font` en `src/ui.rs`: en Windows cuerpo 16px y estilos aplicados
con `all_styles_mut` a los dos temas). NO revercionar los tamaños de macOS
ni el `style_mut` antiguo: el build de Windows necesita esos valores.

### 2. Tests (recomendado)

    cargo test

Los tests sintéticos deben pasar antes de seguir.

### 3. Compilar y generar el instalador

    powershell -ExecutionPolicy Bypass -File .\build_instalador.ps1

El script:

1. localiza o instala Inno Setup 6 (ISCC);
2. `cargo build --release` y copia el exe a `Mover paginas Cortadas 2027.exe`;
3. lee la versión de `Cargo.toml` (fuente única de verdad; **no escribir
   versiones a mano**);
4. ejecuta `iscc` con `installer.iss`.

Salida esperada:

    dist-installers\Mover_Paginas_Cortadas_2027_2.1.0_Win_x64_Installer.exe

(comprueba que el nombre lleve la versión `2.1.0`; si lleva otra, el
`Cargo.toml` está desincronizado: PARAR y reportar).

### 4. Dejar el repo limpio

Los artefactos generados (`Mover paginas Cortadas 2027.exe`,
`dist-installers/`) están en `.gitignore`: `git status --short` no debe
mostrar nada. Solo hay commit si tú has modificado código fuente:

    git status --short
    git add -A
    git commit -m "<mensaje descriptivo>"
    git push origin main

### 5. Adjuntar el instalador a la release EXISTENTE

    gh release upload v2.1.0 "dist-installers\Mover_Paginas_Cortadas_2027_2.1.0_Win_x64_Installer.exe" --clobber -R japr99/Mover_paginas_PDF_pliegos

`--clobber` sustituye el asset si ya existiera con el mismo nombre: así no
se acumulan archivos y el release queda con un único instalador por versión.

### 6. Verificar

    gh release view v2.1.0 -R japr99/Mover_paginas_PDF_pliegos --json assets -q ".assets[].name"

Debe listar exactamente dos assets: el DMG de macOS
(`Mover_Paginas_Cortadas_2027_2.1.0_macOS_Universal.dmg`) y el instalador
de Windows.

## Reglas duras

- **NO** crear releases ni tags nuevos: reutilizar `v2.1.0`.
- **NO** borrar assets existentes del release.
- **NO** editar `Cargo.toml`, `installer.iss` ni versiones «a mano» para
  arreglar un fallo de build: reportar el error tal cual.
- **NO** intentar generar el DMG en Windows (es tarea del Mac).
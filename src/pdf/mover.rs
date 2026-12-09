//! Reordenador (mover páginas) de PDF en streaming.
//!
//! Principio: las páginas NO se modifican en absoluto. El motor solo
//! reconstruye el árbol /Pages con las páginas en el nuevo orden: cada
//! página recibe un diccionario nuevo (entradas de la original VERBATIM,
//! sin tocar ninguna caja + /Parent al raíz nuevo + materialización de
//! claves heredadas que le faltaran). Todos los demás objetos del archivo
//! (streams de contenido, imágenes, fuentes, perfiles ICC, XMP, AcroForm…)
//! se copian VERBATIM, byte a byte, de disco a disco.
//!
//! Lógica de reordenación IDÉNTICA a la app original ("Mover paginas
//! Cortadas PDF.py"): dentro del rango [inicio, fin] (1-based, inclusivo)
//! se procesan grupos de 4 páginas y cada grupo (a, b, c, d) pasa a ser
//! (a, d, b, c).
//!
//! Memoria: O(estructura) — el xref, los ObjStm y los diccionarios de
//! página. El trabajo pesado es I/O de disco, no RAM.

use crate::pdf::parse::{
    self, analyze_object, load_document, serialize_dict, Error, ObjSpan, PageInfo, PdfDocument,
    Result, XrefEntry,
};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

// Mensajes EXACTOS de la app original (mover_paginas).
pub const MSG_ENTEROS: &str = "Los valores de inicio y fin deben ser números enteros válidos.";
pub const MSG_RANGO: &str = "El rango especificado es inválido.";
pub const MSG_INICIO: &str = "El valor de inicio debe ser menor que el valor de fin.";
pub const MSG_MULTIPLO: &str = "El rango especificado debe ser múltiplo de cuatro.";

/// Valida inicio/fin (como texto, igual que los Entry de tkinter) con las
/// reglas EXACTAS de la app original: enteros válidos, dentro del
/// documento, inicio < fin y longitud del rango múltiplo de 4.
/// Devuelve (inicio, fin) como números de página 1-based inclusivo.
pub fn validar(
    inicio_s: &str,
    fin_s: &str,
    total: usize,
) -> std::result::Result<(usize, usize), String> {
    let inicio: i64 = inicio_s.trim().parse().map_err(|_| MSG_ENTEROS.to_string())?;
    let fin: i64 = fin_s.trim().parse().map_err(|_| MSG_ENTEROS.to_string())?;
    let total = total as i64;
    if inicio < 1 || fin < 1 || inicio > total || fin > total {
        return Err(MSG_RANGO.to_string());
    }
    let (inicio, fin) = (inicio as usize, fin as usize);
    if inicio >= fin {
        return Err(MSG_INICIO.to_string());
    }
    if (fin - inicio + 1) % 4 != 0 {
        return Err(MSG_MULTIPLO.to_string());
    }
    Ok((inicio, fin))
}

/// Ruta de salida: misma carpeta que la entrada, "<stem>_movido<ext>"
/// (equivalente exacto a os.path.splitext + "_movido" del original).
pub fn output_path_for(input: &Path) -> PathBuf {
    let stem = input
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let ext = input
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    let name = format!("{}_movido{}", stem, ext);
    match input.parent() {
        Some(p) => p.join(name),
        None => PathBuf::from(name),
    }
}

/// Calcula el nuevo orden de páginas (índices 0-based sobre el árbol).
///
/// Traducción literal del bucle original:
/// ```python
/// for i in range(inicio - 1, fin, 4):
///     if i + 3 < total_paginas:
///         pag[i+1:i+4] = [pag[i+3]] + pag[i+1:i+3]
/// ```
/// Es decir, cada grupo de 4 (a, b, c, d) pasa a ser (a, d, b, c): la
/// 4ª página se coloca en la posición 2 y las dos del medio retroceden.
pub fn calcular_orden(total: usize, inicio: usize, fin: usize) -> Vec<usize> {
    let mut orden: Vec<usize> = (0..total).collect();
    let mut i = inicio - 1; // 0-based (igual que range(inicio - 1, fin, 4))
    while i < fin {
        if i + 3 < total {
            // Valores ANTIGUOS primero (Python evalúa el RHS completo
            // antes de asignar el slice)
            let (b, c, d) = (orden[i + 1], orden[i + 2], orden[i + 3]);
            orden[i + 1] = d;
            orden[i + 2] = b;
            orden[i + 3] = c;
        }
        i += 4;
    }
    orden
}

/// Mueve (reordena) las páginas de `input` según el rango validado
/// [inicio, fin] (1-based, inclusivo) y guarda el resultado en
/// "<input>_movido<ext>" (misma carpeta que el original, como la app
/// Python: junto al archivo de entrada).
///
/// `progress` recibe (diccionarios de página escritos, total).
/// Devuelve la ruta final del archivo movido.
pub fn move_pages(
    input: &Path,
    inicio: usize,
    fin: usize,
    mut progress: impl FnMut(usize, usize),
) -> Result<String> {
    let doc = load_document(input)?;
    let n_pages = doc.pages.len();
    if n_pages == 0 {
        return Err("el PDF no tiene páginas".into());
    }
    // Defensa en profundidad: la UI ya valida, pero el motor también.
    let (inicio, fin) = validar(&inicio.to_string(), &fin.to_string(), n_pages)
        .map_err(Error::new)?;

    // Nuevo orden de páginas
    let orden = calcular_orden(n_pages, inicio, fin);

    // Números de objeto nuevos: a partir del máximo conocido.
    let mut max_num = doc.max_obj_num();
    for stm in doc.objstms.values() {
        for (num, _, _) in &stm.ordered {
            max_num = max_num.max(*num);
        }
    }
    // El /Pages raíz nuevo reutiliza el número del raíz original: así el
    // catálogo (copiado verbatim) sigue apuntando al árbol correcto.
    let pages_root = doc.pages_root_num;

    // Un diccionario nuevo por página, en el nuevo orden. Las entradas de
    // la página original se copian VERBATIM (no se modifica ninguna caja).
    let mut new_dicts: Vec<(u32, Vec<(Vec<u8>, Vec<u8>)>)> = Vec::with_capacity(n_pages);
    let mut next_num = max_num + 1;
    for &idx in &orden {
        let num = next_num;
        next_num += 1;
        new_dicts.push((num, build_page_dict(&doc.pages[idx], pages_root)));
    }

    // Escribir a un .part y renombrar al final (nunca dejar salida a medias).
    let output = output_path_for(input);
    let part = part_path(&output);
    let result = write_output(&doc, &new_dicts, pages_root, input, &part, &mut progress);
    match result {
        Ok(()) => {
            fs::rename(&part, &output)?;
            Ok(output.display().to_string())
        }
        Err(e) => {
            let _ = fs::remove_file(&part);
            Err(e)
        }
    }
}

fn part_path(output: &Path) -> PathBuf {
    let mut s = output.as_os_str().to_os_string();
    s.push(".part");
    PathBuf::from(s)
}

/// Construye el diccionario de una página: entradas de la original
/// VERBATIM (sin tocar MediaBox ni nada) + /Parent al raíz nuevo +
/// materialización de las claves heredadas que la página no definía
/// explícitamente (Resources, CropBox, Rotate, MediaBox), porque el raíz
/// nuevo es plano y no las tiene.
fn build_page_dict(page: &PageInfo, parent_num: u32) -> Vec<(Vec<u8>, Vec<u8>)> {
    let mut entries: Vec<(Vec<u8>, Vec<u8>)> = Vec::with_capacity(page.dict.len() + 4);
    let mut seen_parent = false;
    for (k, v) in &page.dict {
        if k == b"Parent" {
            entries.push((k.clone(), format!("{} 0 R", parent_num).into_bytes()));
            seen_parent = true;
        } else {
            entries.push((k.clone(), v.clone()));
        }
    }
    if !seen_parent {
        entries.push((b"Parent".to_vec(), format!("{} 0 R", parent_num).into_bytes()));
    }
    for (k, v) in &page.inherited {
        if !entries.iter().any(|(ek, _)| ek == k) {
            entries.push((k.clone(), v.clone()));
        }
    }
    entries
}

fn write_output(
    doc: &PdfDocument,
    new_dicts: &[(u32, Vec<(Vec<u8>, Vec<u8>)>)],
    pages_root: u32,
    input: &Path,
    part: &Path,
    progress: &mut dyn FnMut(usize, usize),
) -> Result<()> {
    let out_file =
        File::create(part).map_err(|e| format!("no se puede crear {}: {}", part.display(), e))?;
    let mut w = BufWriter::with_capacity(256 * 1024, out_file);
    let mut inp = File::open(input).map_err(|e| format!("no se puede abrir la entrada: {}", e))?;
    let mut offsets: BTreeMap<u32, u64> = BTreeMap::new();

    // 1. Cabecera (misma versión que el original; doc.version ya trae el %)
    //    + comentario binario.
    w.write_all(doc.version.as_bytes())?;
    w.write_all(b"\n")?;
    w.write_all(b"%\xE2\xE3\xCF\xD3\n")?;

    // 2. Copia verbatim de todos los objetos directos, salvo:
    //    - el /Pages raíz viejo (su número lo reutiliza el raíz nuevo)
    //    - los streams ObjStm (su contenido se extrae como objetos sueltos)
    let objstm_nums: BTreeSet<u32> = doc.objstms.keys().copied().collect();
    let mut copy_nums: Vec<u32> = doc
        .entries
        .iter()
        .filter(|(num, e)| {
            matches!(e, XrefEntry::Offset(_)) && **num != pages_root && !objstm_nums.contains(num)
        })
        .map(|(num, _)| *num)
        .collect();
    copy_nums.sort();

    // Un solo descriptor abierto para resolver /Length indirectos
    let mut len_reader = File::open(input)?;

    for num in &copy_nums {
        if let Some(XrefEntry::Offset(off)) = doc.entries.get(num) {
            let start = w.stream_position()?;
            copy_object_verbatim(&mut inp, &mut w, &mut len_reader, doc, *num, *off)?;
            // Separador obligatorio tras "endobj": la copia verbatim termina
            // justo en la keyword, y sin separador el número del objeto
            // siguiente queda pegado ("endobj3 0 obj"). El tokenizador lee
            // "endobj3" como una sola palabra desconocida (los dígitos no son
            // separadores) y los lectores estrictos como Acrobat rechazan el
            // documento ("error 109 / objeto mal formateado").
            w.write_all(b"\n")?;
            offsets.insert(*num, start);
        }
    }

    // 3. Objetos que vivían dentro de ObjStm: se vuelcan sueltos conservando
    //    su número (las referencias "N G R" siguen siendo válidas).
    let mut stm_nums: Vec<u32> = doc.objstms.keys().copied().collect();
    stm_nums.sort();
    for stm_num in &stm_nums {
        let stm = &doc.objstms[stm_num];
        for (num, start, len) in &stm.ordered {
            if *num == pages_root || offsets.contains_key(num) {
                continue;
            }
            let s = w.stream_position()?;
            w.write_all(format!("{} 0 obj\n", num).as_bytes())?;
            w.write_all(&stm.data[*start..*start + *len])?;
            w.write_all(b"\nendobj\n")?;
            offsets.insert(*num, s);
        }
    }

    // 4. Raíz /Pages nueva (reutilizando el número del raíz original).
    let kids: Vec<String> = new_dicts.iter().map(|(n, _)| format!("{} 0 R", n)).collect();
    let start = w.stream_position()?;
    w.write_all(format!("{} 0 obj\n", pages_root).as_bytes())?;
    w.write_all(
        format!(
            "<</Type /Pages /Kids [{}] /Count {}>>\nendobj\n",
            kids.join(" "),
            new_dicts.len()
        )
        .as_bytes(),
    )?;
    offsets.insert(pages_root, start);

    // 5. Diccionarios de página nuevos (en el nuevo orden).
    let total = new_dicts.len();
    for (idx, (num, dict)) in new_dicts.iter().enumerate() {
        let start = w.stream_position()?;
        w.write_all(format!("{} 0 obj\n", num).as_bytes())?;
        w.write_all(&serialize_dict(dict))?;
        w.write_all(b"\nendobj\n")?;
        offsets.insert(*num, start);
        progress(idx + 1, total);
    }

    // 6. Tabla xref clásica (compatible con cualquier lector).
    let xref_offset = w.stream_position()?;
    let max_obj = *offsets.keys().max().unwrap_or(&0);
    w.write_all(b"xref\n")?;
    w.write_all(format!("0 {}\n", max_obj + 1).as_bytes())?;
    w.write_all(b"0000000000 65535 f \n")?;
    for num in 1..=max_obj {
        match offsets.get(&num) {
            Some(off) => w.write_all(format!("{:010} 00000 n \n", off).as_bytes())?,
            None => w.write_all(b"0000000000 65535 f \n")?,
        }
    }

    // 7. Trailer: mismo /Root (catálogo intacto), /Info e /ID del original.
    w.write_all(b"trailer\n<<\n")?;
    w.write_all(format!("/Root {} 0 R\n", doc.root_num).as_bytes())?;
    if let Some(info) = doc.info_num {
        if offsets.contains_key(&info) {
            w.write_all(format!("/Info {} 0 R\n", info).as_bytes())?;
        }
    }
    if let Some(id) = &doc.id_raw {
        w.write_all(b"/ID ")?;
        w.write_all(id.trim_ascii_bytes())?;
        w.write_all(b"\n")?;
    }
    w.write_all(format!("/Size {}\n", max_obj + 1).as_bytes())?;
    w.write_all(b">>\nstartxref\n")?;
    w.write_all(format!("{}\n%%EOF\n", xref_offset).as_bytes())?;

    w.flush()?;
    w.get_ref().sync_all()?;
    Ok(())
}

trait TrimAscii {
    fn trim_ascii_bytes(&self) -> &[u8];
}
impl TrimAscii for Vec<u8> {
    fn trim_ascii_bytes(&self) -> &[u8] {
        let start = self
            .iter()
            .position(|c| !c.is_ascii_whitespace())
            .unwrap_or(self.len());
        let end = self
            .iter()
            .rposition(|c| !c.is_ascii_whitespace())
            .map(|p| p + 1)
            .unwrap_or(0);
        &self[start..end]
    }
}

/// Copia un objeto directo del archivo de entrada al de salida SIN
/// interpretarlo: cabecera + diccionario + keyword stream se copian de la
/// ventana leída; los datos del stream se copian en chunks de 64 KB; la
/// cola (endstream/endobj) se localiza tras los datos.
fn copy_object_verbatim(
    inp: &mut File,
    out: &mut impl Write,
    mut len_reader: &mut File,
    doc: &PdfDocument,
    num: u32,
    offset: u64,
) -> Result<()> {
    // Ventana para la estructura del objeto; crece si hiciera falta
    // (diccionarios con arrays inline grandes son raros pero legales).
    let mut window = parse::read_at(inp, offset, 64 * 1024)?;
    let mut resolve_length = |rnum: u32| -> Result<u64> {
        let entry = doc
            .entries
            .get(&rnum)
            .cloned()
            .ok_or_else(|| format!("objeto /Length {} inexistente", rnum))?;
        match entry {
            XrefEntry::Offset(o) => {
                let b = parse::read_at(&mut len_reader, o, 4096)?;
                // El objeto empieza con "N G obj"; el número está justo después.
                let pos = b
                    .windows(3)
                    .position(|w| w == b"obj")
                    .ok_or_else(|| Error::new("objeto /Length sin keyword 'obj'"))?;
                parse::first_num(&b[pos + 3..]).ok_or_else(|| Error::new("objeto /Length sin número"))
            }
            XrefEntry::InObjStm(stm_num, idx) => {
                let stm = doc
                    .objstms
                    .get(&stm_num)
                    .ok_or_else(|| Error::new("ObjStm de /Length no disponible"))?;
                let (_, start, len) = *stm
                    .ordered
                    .get(idx as usize)
                    .ok_or_else(|| Error::new("índice /Length fuera de rango"))?;
                let body = &stm.data[start..start + len];
                // Localizar "/Length" y tomar el valor que le sigue
                let pos = body
                    .windows(7)
                    .position(|w| w == b"/Length")
                    .ok_or_else(|| Error::new("objeto sin /Length en ObjStm"))?;
                parse::first_num(&body[pos + 7..])
                    .ok_or_else(|| Error::new("objeto /Length sin número"))
            }
            XrefEntry::Free => Err(Error::new("objeto /Length liberado")),
        }
    };

    let span = loop {
        match analyze_object(&window, num, &mut resolve_length) {
            Ok(sp) => break sp,
            Err(e) => {
                if window.len() >= 32 * 1024 * 1024 {
                    return Err(format!("objeto {}: {}", num, e).into());
                }
                window = parse::read_at(inp, offset, window.len() * 4)?;
            }
        }
    };

    match span {
        ObjSpan::Fits(end) => {
            out.write_all(&window[..end])?;
        }
        ObjSpan::Stream { struct_end, length } => {
            // Cabecera + diccionario + "stream" + EOL: tal cual.
            out.write_all(&window[..struct_end])?;
            // Datos del stream: crudos, en chunks (nunca se cargan enteros).
            inp.seek(SeekFrom::Start(offset + struct_end as u64))?;
            let mut remaining = length;
            let mut buf = vec![0u8; 64 * 1024];
            while remaining > 0 {
                let want = std::cmp::min(remaining, buf.len() as u64) as usize;
                let n = inp
                    .read(&mut buf[..want])
                    .map_err(|e| format!("objeto {}: error de lectura de stream: {}", num, e))?;
                if n == 0 {
                    return Err(format!(
                        "objeto {}: stream truncado en el archivo original",
                        num
                    )
                    .into());
                }
                out.write_all(&buf[..n])?;
                remaining -= n as u64;
            }
            // Cola: tras los datos viene "endstream" y "endobj".
            let tail_off = offset + struct_end as u64 + length;
            let mut tail = parse::read_at(inp, tail_off, 256)?;
            loop {
                if let Some(rel) = tail.windows(6).position(|w| w == b"endobj") {
                    out.write_all(&tail[..rel + 6])?;
                    return Ok(());
                }
                if tail.len() >= 64 * 1024 {
                    return Err(format!("objeto {}: 'endobj' final no encontrado", num).into());
                }
                let more = parse::read_at(inp, tail_off + tail.len() as u64, 256)?;
                if more.is_empty() {
                    return Err(format!(
                        "objeto {}: archivo terminado antes de 'endobj'",
                        num
                    )
                    .into());
                }
                tail.extend_from_slice(&more);
            }
        }
    }
    Ok(())
}

//! Parsing estructural de PDF: xref (clásico y streams), object streams (ObjStm)
//! y árbol de páginas con resolución de herencia.
//!
//! Diseño de memoria: solo se lee lo necesario mediante seeks a offsets concretos
//! (xref, ObjStm, diccionarios de página). Los streams de contenido nunca se
//! leen aquí: al mover páginas se copian en crudo. La RAM es O(estructura), no
//! O(archivo).

use flate2::read::ZlibDecoder;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

pub type Result<T> = std::result::Result<T, Error>;

/// Error del motor PDF (mensaje legible para mostrar en la UI).
#[derive(Debug)]
pub struct Error {
    pub msg: String,
}

impl Error {
    pub fn new(msg: impl Into<String>) -> Self {
        Self { msg: msg.into() }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.msg)
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self { msg: e.to_string() }
    }
}

impl From<String> for Error {
    fn from(msg: String) -> Self {
        Self { msg }
    }
}

impl From<&str> for Error {
    fn from(msg: &str) -> Self {
        Self { msg: msg.to_string() }
    }
}

/// Entrada de la tabla xref para un número de objeto.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum XrefEntry {
    /// Objeto almacenado directamente en el archivo, en este offset.
    Offset(u64),
    /// Objeto comprimido dentro del ObjStm (número de objeto ObjStm, índice interno).
    InObjStm(u32, u32),
    /// Objeto liberado (o inexistente).
    Free,
}

/// Un object stream ya descomprimido, con los objetos internos indexados.
pub struct ObjStm {
    /// Contenido descomprimido completo.
    pub data: Vec<u8>,
    /// Objetos internos EN ORDEN DE CABECERA (índice xref tipo 2):
    /// (número de objeto, offset, longitud) dentro de `data`.
    pub ordered: Vec<(u32, usize, usize)>,
}

/// Documento PDF parseado (solo estructura).
pub struct PdfDocument {
    pub path: PathBuf,
    pub version: String,
    /// Entrada xref por número de objeto (versión más reciente; los /Prev más
    /// antiguos solo aportan objetos ausentes).
    pub entries: BTreeMap<u32, XrefEntry>,
    /// Objeto ObjStm ya descomprimido, por número de objeto.
    pub objstms: HashMap<u32, ObjStm>,
    pub root_num: u32,
    /// Número de objeto del /Pages raíz original (se reutiliza para el árbol nuevo).
    pub pages_root_num: u32,
    pub info_num: Option<u32>,
    pub id_raw: Option<Vec<u8>>,
    pub size: u32,
    /// Páginas del árbol original, en orden, con su herencia resuelta.
    pub pages: Vec<PageInfo>,
}

/// Información de una página original del árbol.
#[derive(Clone, Debug)]
pub struct PageInfo {
    /// Claves/valores crudos del diccionario de página (en orden de origen).
    pub dict: Vec<(Vec<u8>, Vec<u8>)>,
    /// MediaBox efectivo resuelto [left, bottom, right, top].
    pub mediabox: [f64; 4],
    /// Claves heredadas de los ancestros que la página no define explícitamente
    /// (Resources, CropBox, Rotate…), listas para materializar en la copia.
    pub inherited: Vec<(Vec<u8>, Vec<u8>)>,
}

impl PdfDocument {
    pub fn max_obj_num(&self) -> u32 {
        self.entries.keys().copied().max().unwrap_or(0).max(self.size.saturating_sub(1))
    }

    /// Devuelve el objeto (bytes crudos del diccionario + pares parseados) para
    /// un número de objeto, leyendo solo lo necesario del archivo.
    pub fn read_dict(&self, file: &mut File, num: u32) -> Result<Vec<(Vec<u8>, Vec<u8>)>> {
        let entry = self
            .entries
            .get(&num)
            .cloned()
            .ok_or_else(|| format!("objeto {} no existe en el xref", num))?;
        self.read_dict_entry(file, &entry)
    }

    pub fn read_dict_entry(
        &self,
        file: &mut File,
        entry: &XrefEntry,
    ) -> Result<Vec<(Vec<u8>, Vec<u8>)>> {
        match entry {
            XrefEntry::Offset(off) => {
                let bytes = read_at(file, *off, 16 * 1024)?;
                let dict = extract_dict_bytes(&bytes)?;
                parse_dict(&dict)
            }
            XrefEntry::InObjStm(stm_num, idx) => {
                let stm = self
                    .objstms
                    .get(stm_num)
                    .ok_or_else(|| format!("ObjStm {} no disponible", stm_num))?;
                // El índice del xref tipo 2 es la posición en el orden de cabecera
                let (_, start, len) = *stm
                    .ordered
                    .get(*idx as usize)
                    .ok_or_else(|| {
                        format!("índice {} fuera de rango en ObjStm {}", idx, stm_num)
                    })?;
                // El cuerpo del objeto dentro del ObjStm puede traer espacios:
                // localizar el '<<' antes de parsear.
                let body = extract_dict_bytes(&stm.data[start..start + len])
                    .map_err(|e| format!("ObjStm {} idx {}: {}", stm_num, idx, e))?;
                Ok(parse_dict(&body)?)
            }
            XrefEntry::Free => Err(Error::new("objeto liberado en el xref")),
        }
    }
}

/// Lee `max` bytes desde `offset` (lectura perezosa, nunca carga el archivo).
pub fn read_at(file: &mut File, offset: u64, max: usize) -> Result<Vec<u8>> {
    file.seek(SeekFrom::Start(offset))
        .map_err(|e| format!("seek a {}: {}", offset, e))?;
    let mut buf = vec![0u8; max];
    let mut got = 0;
    while got < max {
        let n = file.read(&mut buf[got..]).map_err(|e| format!("read: {}", e))?;
        if n == 0 {
            break;
        }
        got += n;
    }
    buf.truncate(got);
    Ok(buf)
}

// ---------------------------------------------------------------------------
// Parser de diccionarios PDF
// ---------------------------------------------------------------------------

/// Extrae el texto "<<...>>" balanceado de un buffer que puede tener prefijos
/// (cabecera "N G obj", etc.). Devuelve los bytes del diccionario incluyendo
/// los delimitadores.
pub fn extract_dict_bytes(buf: &[u8]) -> Result<Vec<u8>> {
    let start = find_dict_start(buf).ok_or("no se encontró '<<'")?;
    let mut depth = 0i32;
    let mut i = start;
    while i < buf.len() - 1 {
        if buf[i] == b'<' && buf[i + 1] == b'<' {
            depth += 1;
            i += 2;
        } else if buf[i] == b'>' && buf[i + 1] == b'>' {
            depth -= 1;
            i += 2;
            if depth == 0 {
                return Ok(buf[start..i].to_vec());
            }
        } else {
            i += 1;
        }
    }
    Err("diccionario sin cerrar".into())
}

/// Localiza el primer '<<' que empieza un diccionario (ignora '<<' dentro de
/// strings, arrays o comentarios).
fn find_dict_start(buf: &[u8]) -> Option<usize> {
    let mut i = 0;
    while i < buf.len() {
        match buf[i] {
            b'%' => {
                while i < buf.len() && buf[i] != b'\n' {
                    i += 1;
                }
            }
            b'(' => i = skip_literal_string(buf, i),
            b'<' if i + 1 < buf.len() && buf[i + 1] == b'<' => return Some(i),
            b'[' => {
                // Saltar arrays completos (pueden contener '<<' anidados)
                i = skip_array(buf, i);
            }
            _ => i += 1,
        }
    }
    None
}

fn is_delim(c: u8) -> bool {
    c.is_ascii_whitespace() || matches!(c, b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'/' | b'%')
}

/// Avanza tras una literal string "(...)" con anidación y escapes.
fn skip_literal_string(buf: &[u8], start: usize) -> usize {
    let mut i = start + 1;
    let mut depth = 1i32;
    while i < buf.len() && depth > 0 {
        match buf[i] {
            // Barra invertida: saltar el carácter escapado COMPLETO
            // (\( no abre nivel, \) no cierra, \\ no es escape de escape…)
            b'\\' => i += 2,
            b'(' => {
                depth += 1;
                i += 1;
            }
            b')' => {
                depth -= 1;
                i += 1;
            }
            _ => i += 1,
        }
    }
    i
}

/// Avanza tras un array "[...]" balanceado.
fn skip_array(buf: &[u8], start: usize) -> usize {
    let mut i = start + 1;
    let mut depth = 1i32;
    while i < buf.len() && depth > 0 {
        match buf[i] {
            b'%' => {
                while i < buf.len() && buf[i] != b'\n' {
                    i += 1;
                }
            }
            b'(' => i = skip_literal_string(buf, i),
            b'<' if i + 1 < buf.len() && buf[i + 1] == b'<' => {
                // Diccionario anidado
                match find_dict_start(&buf[i..]) {
                    Some(_) => {
                        let abs = i;
                        match dict_end(&buf, abs) {
                            Some(e) => i = e,
                            None => return buf.len(),
                        }
                    }
                    None => return buf.len(),
                }
            }
            b'[' => {
                depth += 1;
                i += 1;
            }
            b']' => {
                depth -= 1;
                i += 1;
            }
            _ => i += 1,
        }
    }
    i
}

/// Fin (exclusivo) del diccionario que empieza en `start`.
fn dict_end(buf: &[u8], start: usize) -> Option<usize> {
    match extract_dict_bytes(&buf[start..]) {
        Ok(d) => Some(start + d.len()),
        Err(_) => None,
    }
}

/// Parsea un diccionario "<< /K V /K V ... >>" a pares (clave sin '/', valor crudo).
pub fn parse_dict(bytes: &[u8]) -> Result<Vec<(Vec<u8>, Vec<u8>)>> {
    let mut pairs = Vec::new();
    let mut i = 0;
    // Esperar '<<'
    skip_ws_comments(bytes, &mut i);
    if bytes.len() < i + 2 || bytes[i] != b'<' || bytes[i + 1] != b'<' {
        return Err("parse_dict: no empieza con '<<'".into());
    }
    i += 2;
    loop {
        skip_ws_comments(bytes, &mut i);
        if i >= bytes.len() {
            return Err("parse_dict: fin inesperado".into());
        }
        if bytes[i] == b'>' && i + 1 < bytes.len() && bytes[i + 1] == b'>' {
            break;
        }
        if bytes[i] != b'/' {
            return Err(format!(
                "parse_dict: se esperaba nombre en offset {}: {:?}",
                i,
                &bytes[i..std::cmp::min(i + 20, bytes.len())]
            )
            .into());
        }
        i += 1;
        let key_start = i;
        while i < bytes.len() && !is_delim(bytes[i]) {
            i += 1;
        }
        let key = bytes[key_start..i].to_vec();
        skip_ws_comments(bytes, &mut i);
        let val_start = i;
        i = scan_value(bytes, i)?;
        let val = bytes[val_start..i].to_vec();
        pairs.push((key, val));
    }
    Ok(pairs)
}

fn skip_ws_comments(buf: &[u8], i: &mut usize) {
    loop {
        while *i < buf.len() && (buf[*i] as char).is_ascii_whitespace() {
            *i += 1;
        }
        if *i < buf.len() && buf[*i] == b'%' {
            while *i < buf.len() && buf[*i] != b'\n' {
                *i += 1;
            }
        } else {
            break;
        }
    }
}

/// Escanea un valor PDF completo desde `i` y devuelve el offset final (exclusivo).
fn scan_value(buf: &[u8], mut i: usize) -> Result<usize> {
    skip_ws_comments(buf, &mut i);
    if i >= buf.len() {
        return Err("scan_value: fin inesperado".into());
    }
    match buf[i] {
        b'<' if i + 1 < buf.len() && buf[i + 1] == b'<' => {
            // Diccionario
            let end = dict_end(buf, i).ok_or("diccionario sin cerrar")?;
            Ok(end)
        }
        b'<' => {
            // Hex string
            while i < buf.len() && buf[i] != b'>' {
                i += 1;
            }
            Ok(i + 1)
        }
        b'(' => Ok(skip_literal_string(buf, i)),
        b'[' => {
            // Array: usar skip_array pero validando
            let end = skip_array(buf, i);
            Ok(end)
        }
        b'/' => {
            // Nombre
            i += 1;
            while i < buf.len() && !is_delim(buf[i]) {
                i += 1;
            }
            Ok(i)
        }
        _ => {
            // Número, keyword o referencia "N G R"
            let tok_start = i;
            while i < buf.len() && !is_delim(buf[i]) {
                i += 1;
            }
            let tok = &buf[tok_start..i];
            if is_all_digits(tok) {
                // ¿Referencia? "N G R"
                let mut j = i;
                skip_ws_comments(buf, &mut j);
                let g_start = j;
                while j < buf.len() && !is_delim(buf[j]) {
                    j += 1;
                }
                let g = &buf[g_start..j];
                if is_all_digits(g) {
                    let mut k = j;
                    skip_ws_comments(buf, &mut k);
                    if buf.len() >= k + 1 && buf[k] == b'R' && (k + 1 >= buf.len() || is_delim(buf[k + 1]))
                    {
                        return Ok(k + 1);
                    }
                }
            }
            Ok(i)
        }
    }
}

fn is_all_digits(b: &[u8]) -> bool {
    !b.is_empty() && b.iter().all(|c| c.is_ascii_digit())
}

/// Serializa pares (clave, valor) como diccionario PDF.
pub fn serialize_dict(pairs: &[(Vec<u8>, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::with_capacity(64);
    out.extend_from_slice(b"<<");
    for (k, v) in pairs {
        out.push(b' ');
        out.push(b'/');
        out.extend_from_slice(k);
        out.push(b' ');
        out.extend_from_slice(v);
    }
    out.extend_from_slice(b" >>");
    out
}

// ---------------------------------------------------------------------------
// Descomprimión y predictores
// ---------------------------------------------------------------------------

/// Descomprime un stream FlateDecode aplicando el predictor PNG si procede.
pub fn inflate(data: &[u8], predictor: u32, columns: u32) -> Result<Vec<u8>> {
    let mut dec = ZlibDecoder::new(data);
    let mut out = Vec::new();
    dec.read_to_end(&mut out)
        .map_err(|e| format!("zlib: {}", e))?;
    if predictor >= 10 {
        out = apply_png_predictor(&out, predictor, columns as usize)?;
    }
    Ok(out)
}

fn apply_png_predictor(data: &[u8], predictor: u32, columns: usize) -> Result<Vec<u8>> {
    let _ = predictor; // 10-15: el tipo de filtro va por fila en el primer byte
    if columns == 0 {
        return Err("predictor PNG sin /Columns".into());
    }
    let row_size = columns + 1;
    if data.len() % row_size != 0 {
        return Err("datos de predictor PNG alineados mal".into());
    }
    let mut out = Vec::with_capacity(data.len());
    let mut prev = vec![0u8; row_size - 1];
    for row in data.chunks(row_size) {
        // Cada fila lleva su propio byte de tipo de filtro (0=None, 1=Sub,
        // 2=Up, 3=Average, 4=Paeth)
        let ft = row[0];
        let mut cur = row[1..].to_vec();
        match ft {
            1 => {
                for j in 1..cur.len() {
                    cur[j] = cur[j].wrapping_add(cur[j - 1]);
                }
            }
            2 => {
                for j in 0..cur.len() {
                    cur[j] = cur[j].wrapping_add(prev[j]);
                }
            }
            3 => {
                for j in 0..cur.len() {
                    let left = if j > 0 { cur[j - 1] } else { 0 };
                    cur[j] = cur[j].wrapping_add((left as u16 + prev[j] as u16 / 2) as u8);
                }
            }
            4 => {
                for j in 0..cur.len() {
                    let left = if j > 0 { cur[j - 1] } else { 0 };
                    let up = prev[j];
                    let ul = if j > 0 { prev[j - 1] } else { 0 };
                    cur[j] = cur[j].wrapping_add(paeth(left, up, ul));
                }
            }
            _ => {} // 0 (None) o inesperado: dejar tal cual
        }
        out.extend_from_slice(&cur);
        prev = cur;
    }
    Ok(out)
}

fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let p = a as i32 + b as i32 - c as i32;
    let pa = (p - a as i32).abs();
    let pb = (p - b as i32).abs();
    let pc = (p - c as i32).abs();
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}

// ---------------------------------------------------------------------------
// Localización de objetos en el archivo (para copia verbatim)
// ---------------------------------------------------------------------------

/// Resultado de analizar la estructura de un objeto.
pub enum ObjSpan {
    /// El objeto entero cabe en la ventana leída: fin relativo (exclusivo).
    Fits(usize),
    /// Objeto con stream: `struct_end` es el fin relativo de cabecera+diccionario+
    /// keyword "stream"+EOL; los datos ocupan [`struct_end`, struct_end+length);
    /// tras ellos viene "endstream endobj".
    Stream {
        struct_end: usize,
        length: u64,
    },
}

/// Analiza un objeto cuyo inicio está al principio de `buf`.
/// `resolve_length` resuelve un /Length indirecto ("N G R") leyendo ese objeto.
pub fn analyze_object(
    buf: &[u8],
    num: u32,
    resolve_length: &mut dyn FnMut(u32) -> Result<u64>,
) -> Result<ObjSpan> {
    // Verificar cabecera "N G obj"
    let header = format!("{} ", num);
    if !buf.starts_with(header.as_bytes()) {
        return Err(format!(
            "offset no corresponde al objeto {} (empieza con {:?})",
            num,
            &buf[..std::cmp::min(16, buf.len())]
        )
        .into());
    }
    let mut i = header.len();
    while i < buf.len() && buf[i].is_ascii_digit() {
        i += 1;
    }
    while i < buf.len() && buf[i].is_ascii_whitespace() {
        i += 1;
    }
    if !buf[i..std::cmp::min(i + 3, buf.len())].starts_with(b"obj") {
        return Err(format!("cabecera 'obj' esperada en el objeto {}", num).into());
    }
    i += 3;

    // Valor del objeto: ¿diccionario (+ posible stream) o cualquier otro
    // valor (array, número, cadena…)? Los objetos-valor que no son
    // diccionario (p.ej. un array de espacio de color) son legales y NO
    // pueden tener stream.
    skip_ws_comments(buf, &mut i);
    if i >= buf.len() {
        return Err(format!("obj {}: objeto truncado", num).into());
    }
    let is_dict = buf[i] == b'<' && i + 1 < buf.len() && buf[i + 1] == b'<';
    if !is_dict {
        // Escanear el valor correctamente (cadenas con escapes binarios,
        // arrays anidados…) y copiar hasta "endobj".
        let mut j = scan_value(buf, i).map_err(|e| format!("obj {}: {}", num, e))?;
        skip_ws_comments(buf, &mut j);
        while j < buf.len() && &buf[j..std::cmp::min(j + 6, buf.len())] != b"endobj" {
            j += 1;
        }
        if j >= buf.len() {
            return Err(format!("obj {}: 'endobj' no encontrado", num).into());
        }
        return Ok(ObjSpan::Fits(j + 6));
    }

    // Diccionario
    let dict_start = i;
    let dict_bytes = extract_dict_bytes(&buf[dict_start..])
        .map_err(|e| format!("obj {}: {}", num, e))?;
    let dict_end_rel = dict_start + dict_bytes.len();

    // ¿Stream?
    let mut j = dict_end_rel;
    skip_ws_comments(buf, &mut j);
    if buf.len() >= j + 6 && &buf[j..j + 6] == b"stream" {
        j += 6;
        if j < buf.len() && buf[j] == b'\r' {
            j += 1;
        }
        if j < buf.len() && buf[j] == b'\n' {
            j += 1;
        }
        let pairs = parse_dict(&dict_bytes)?;
        let length_val = pairs
            .iter()
            .find(|(k, _)| k == b"Length")
            .map(|(_, v)| v.clone())
            .ok_or_else(|| format!("obj {}: stream sin /Length", num))?;
        let length: u64 = if is_all_digits(&length_val) {
            String::from_utf8_lossy(&length_val)
                .trim()
                .parse()
                .map_err(|e| format!("obj {}: /Length inválido: {}", num, e))?
        } else {
            // /Length indirecto: "N G R"
            let s = String::from_utf8_lossy(&length_val);
            let mut it = s.split_whitespace();
            let rnum: u32 = it
                .next()
                .and_then(|t| t.parse().ok())
                .ok_or_else(|| format!("obj {}: /Length indirecto ilegible", num))?;
            let _gen = it.next();
            let _r = it.next();
            resolve_length(rnum)?
        };
        return Ok(ObjSpan::Stream {
            struct_end: j,
            length,
        });
    }

    // Sin stream: hasta "endobj"
    i = dict_end_rel;
    while i < buf.len() && &buf[i..std::cmp::min(i + 6, buf.len())] != b"endobj" {
        i += 1;
    }
    if i >= buf.len() {
        return Err(format!("obj {}: 'endobj' no encontrado", num).into());
    }
    Ok(ObjSpan::Fits(i + 6))
}

// ---------------------------------------------------------------------------
// Carga del documento
// ---------------------------------------------------------------------------

/// Carga y parsea la estructura de un PDF.
pub fn load_document(path: &Path) -> Result<PdfDocument> {
    let mut file = File::open(path).map_err(|e| format!("no se puede abrir {}: {}", path.display(), e))?;
    let meta = file.metadata().map_err(|e| e.to_string())?;
    let file_len = meta.len();

    // Versión
    let head = read_at(&mut file, 0, 1024)?;
    let version = if head.starts_with(b"%PDF-") {
        let end = head
            .iter()
            .position(|&c| c == b'\n' || c == b'\r')
            .unwrap_or(std::cmp::min(head.len(), 16));
        String::from_utf8_lossy(&head[..end]).to_string()
    } else {
        return Err("no es un PDF válido (falta cabecera %PDF-)".into());
    };

    // Último startxref
    let tail_size = std::cmp::min(file_len, 1024 * 1024) as usize;
    let tail = read_at(&mut file, file_len - tail_size as u64, tail_size)?;
    let startxref_off = tail
        .windows(9)
        .rposition(|w| w == b"startxref")
        .ok_or("no se encontró 'startxref'")?;
    let after = &tail[startxref_off + 9..];
    let xref_offset: u64 = {
        let s: Vec<u8> = after
            .iter()
            .copied()
            .take_while(|c| c.is_ascii_whitespace() || c.is_ascii_digit())
            .collect();
        String::from_utf8_lossy(&s)
            .trim()
            .parse()
            .map_err(|e| format!("startxref inválido: {}", e))?
    };

    // Cadena de secciones xref (la más reciente primero; /Prev apunta a más antiguas)
    let mut entries: BTreeMap<u32, XrefEntry> = BTreeMap::new();
    let mut root_num: Option<u32> = None;
    let mut info_num: Option<u32> = None;
    let mut id_raw: Option<Vec<u8>> = None;
    let mut size: u32 = 0;
    let mut encrypted = false;

    let mut off = xref_offset;
    let mut depth = 0;
    while depth < 16 {
        let sec = parse_xref_section(&mut file, off, file_len)?;
        for (num, entry) in sec.entries {
            entries.entry(num).or_insert(entry);
        }
        if root_num.is_none() {
            root_num = sec.root;
        }
        if info_num.is_none() {
            info_num = sec.info;
        }
        if id_raw.is_none() {
            id_raw = sec.id;
        }
        if sec.size > size {
            size = sec.size;
        }
        encrypted |= sec.encrypted;
        match sec.prev {
            Some(p) => {
                off = p;
                depth += 1;
            }
            None => break,
        }
    }

    let root_num = root_num.ok_or("trailer sin /Root")?;
    if encrypted {
        return Err("PDF cifrado: no es compatible con esta aplicación".into());
    }

    // Descomprimir ObjStm referenciados
    let mut objstms: HashMap<u32, ObjStm> = HashMap::new();
    let stm_refs: BTreeSet<u32> = entries
        .values()
        .filter_map(|e| match e {
            XrefEntry::InObjStm(n, _) => Some(*n),
            _ => None,
        })
        .collect();
    for stm_num in stm_refs {
        let stm = load_objstm(&mut file, &entries, stm_num)?;
        objstms.insert(stm_num, stm);
    }

    let doc = PdfDocument {
        path: path.to_path_buf(),
        version,
        entries,
        objstms,
        root_num,
        pages_root_num: 0,
        info_num,
        id_raw,
        size,
        pages: Vec::new(),
    };

    // Árbol de páginas
    let mut doc = doc;
    let catalog = doc.read_dict(&mut file, doc.root_num)?;
    let pages_ref = catalog
        .iter()
        .find(|(k, _)| k == b"Pages")
        .map(|(_, v)| v.clone())
        .ok_or("catálogo sin /Pages")?;
    let pages_root_num = extract_ref_num(&pages_ref).ok_or("/Pages no es una referencia")?;
    doc.pages_root_num = pages_root_num;

    let root_dict = doc.read_dict(&mut file, pages_root_num)?;
    let kids_ref = root_dict
        .iter()
        .find(|(k, _)| k == b"Kids")
        .map(|(_, v)| v.clone())
        .ok_or("/Pages sin /Kids")?;

    let mut pages = Vec::new();
    walk_page_tree(&mut file, &doc, pages_root_num, &kids_ref, &mut pages, 0)?;

    if pages.is_empty() {
        return Err("el PDF no tiene páginas".into());
    }
    doc.pages = pages;
    Ok(doc)
}

/// Extrae el número de objeto de una referencia "N G R".
/// Primer token numérico de un valor PDF crudo: "48 0 R" -> 48, "12" -> 12,
/// "-3.5" -> -3 (truncado a entero, solo se usa para enteros positivos).
pub fn first_num(bytes: &[u8]) -> Option<u64> {
    String::from_utf8_lossy(bytes)
        .split(|c: char| !(c.is_ascii_digit() || c == '-' || c == '+'))
        .find_map(|t| t.parse::<u64>().ok())
}

pub fn extract_ref_num(val: &[u8]) -> Option<u32> {
    let s = std::str::from_utf8(val).ok()?;
    let mut it = s.split_whitespace();
    let num: u32 = it.next()?.parse().ok()?;
    let _gen: u32 = it.next()?.parse().ok()?;
    let r = it.next()?;
    if r == "R" {
        Some(num)
    } else {
        None
    }
}

/// Extrae todos los números de objeto de un array de referencias "[N G R ...]".
pub fn extract_ref_list(val: &[u8]) -> Vec<u32> {
    // Los corchetes también son separadores: "[3 0 R]" -> ["3","0","R"]
    let s = String::from_utf8_lossy(val);
    let toks: Vec<&str> = s
        .split(|c: char| c == '[' || c == ']' || c.is_ascii_whitespace())
        .filter(|t| !t.is_empty())
        .collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i + 2 < toks.len() {
        if toks[i].parse::<u32>().is_ok()
            && toks[i + 1].parse::<u32>().is_ok()
            && toks[i + 2] == "R"
        {
            out.push(toks[i].parse().unwrap());
            i += 3;
        } else {
            i += 1;
        }
    }
    out
}

struct XrefSection {
    entries: BTreeMap<u32, XrefEntry>,
    root: Option<u32>,
    info: Option<u32>,
    id: Option<Vec<u8>>,
    size: u32,
    encrypted: bool,
    prev: Option<u64>,
}

fn parse_xref_section(file: &mut File, off: u64, file_len: u64) -> Result<XrefSection> {
    if off == 0 || off >= file_len {
        return Err(format!("offset xref fuera de rango: {}", off).into());
    }
    let probe = read_at(file, off, 64)?;
    if probe.starts_with(b"xref") {
        parse_classic_xref(file, off, file_len)
    } else {
        parse_xref_stream(file, off)
    }
}

fn parse_xref_stream(file: &mut File, off: u64) -> Result<XrefSection> {
    let buf = read_at(file, off, 32 * 1024)?;
    // Cabecera "N G obj"
    let sp1 = buf
        .iter()
        .position(|&c| c == b' ')
        .ok_or("xref stream sin cabecera")?;
    let rest = &buf[sp1 + 1..];
    let sp2 = rest
        .iter()
        .position(|&c| c.is_ascii_whitespace())
        .ok_or("xref stream sin generación")?;
    let dict_start = sp1 + 1 + sp2 + 1;
    let dict_bytes = extract_dict_bytes(&buf[dict_start..])?;
    let dict = parse_dict(&dict_bytes)?;

    let get = |key: &[u8]| -> Option<Vec<u8>> {
        dict.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone())
    };
    let get_num = |key: &[u8]| -> Option<u64> {
        get(key).and_then(|v| first_num(&v))
    };

    if get(b"Type").as_deref() != Some(&b"/XRef"[..]) {
        return Err("objeto en startxref no es un XRef stream".into());
    }

    let w: Vec<u32> = {
        let w_val = get(b"W").ok_or("xref stream sin /W")?;
        let s = String::from_utf8_lossy(&w_val);
        s.trim_matches(|c| c == '[' || c == ']')
            .split_whitespace()
            .filter_map(|t| t.parse().ok())
            .collect()
    };
    if w.len() != 3 {
        return Err("/W inválido".into());
    }
    // Sin /Index, la sección cubre [0, /Size)
    let index: Vec<u32> = match get(b"Index") {
        Some(index_val) => {
            let s = String::from_utf8_lossy(&index_val);
            s.trim_matches(|c| c == '[' || c == ']')
                .split_whitespace()
                .filter_map(|t| t.parse().ok())
                .collect()
        }
        None => vec![0, get_num(b"Size").unwrap_or(0) as u32],
    };

    // Datos del stream (¡stream_kw es relativo a buf, que empieza en off!)
    let stream_kw = find_stream_keyword(&buf, dict_start + dict_bytes.len())?;
    let length = get_num(b"Length").ok_or("xref stream sin /Length")?;
    let stream_data = read_at(file, off + stream_kw, length as usize)?;

    // Predictor/Columns pueden estar anidados en /DecodeParms
    let mut predictor = get_num(b"Predictor");
    let mut columns = get_num(b"Columns");
    if let Some(dp) = get(b"DecodeParms") {
        if let Ok(dp_bytes) = extract_dict_bytes(&dp) {
            if let Ok(dp_dict) = parse_dict(&dp_bytes) {
                let dp_num = |k: &[u8]| -> Option<u64> {
                    dp_dict.iter().find(|(kk, _)| kk == k).and_then(|(_, v)| first_num(v))
                };
                predictor = predictor.or_else(|| dp_num(b"Predictor"));
                columns = columns.or_else(|| dp_num(b"Columns"));
            }
        }
    }
    let predictor = predictor.unwrap_or(1);
    let columns = columns.unwrap_or(1);
    let filter = get(b"Filter");
    let decoded = match filter.as_deref() {
        // El valor trae la diagonal ("/FlateDecode"); puede venir en array.
        Some(f) if String::from_utf8_lossy(f).contains("FlateDecode") => {
            inflate(&stream_data, predictor as u32, columns as u32)
                .map_err(|e| format!("xref stream @{}: {}", off, e))?
        }
        Some(f) => return Err(format!("filtro de xref stream no soportado: {}", String::from_utf8_lossy(f)).into()),
        None => stream_data,
    };

    let entry_size: usize = w.iter().map(|&x| x as usize).sum();
    let mut entries = BTreeMap::new();
    let mut row = 0usize;
    // Iterar secciones de /Index
    let mut pos = 0;
    while pos + 1 < index.len() {
        let start_num = index[pos] as u64;
        let count = index[pos + 1] as usize;
        pos += 2;
        for r in 0..count {
            let base = (row + r) * entry_size;
            if base + entry_size > decoded.len() {
                break;
            }
            let e = &decoded[base..base + entry_size];
            let mut fields = Vec::new();
            let mut p = 0;
            for &width in &w {
                let width = width as usize;
                let mut val: u64 = 0;
                for &byte in &e[p..p + width] {
                    val = (val << 8) | byte as u64;
                }
                fields.push(val);
                p += width;
            }
            let obj_num = start_num + r as u64;
            let t = if w[0] > 0 { fields[0] } else { 1 };
            let entry = match t {
                1 => XrefEntry::Offset(fields[1]),
                2 => XrefEntry::InObjStm(fields[1] as u32, fields[2] as u32),
                _ => XrefEntry::Free,
            };
            entries.insert(obj_num as u32, entry);
        }
        row += count;
    }

    Ok(XrefSection {
        entries,
        root: get_num(b"Root").map(|x| x as u32),
        info: get_num(b"Info").map(|x| x as u32),
        id: get(b"ID"),
        size: get_num(b"Size").unwrap_or(0) as u32,
        encrypted: dict.iter().any(|(k, _)| k == b"Encrypt"),
        prev: get_num(b"Prev"),
    })
}

/// Localiza el offset absoluto del keyword "stream" después del diccionario.
fn find_stream_keyword(buf: &[u8], from: usize) -> Result<u64> {
    // Devuelve el offset del primer byte tras "stream"+EOL (inicio de datos)
    let mut i = from;
    while i < buf.len() {
        if buf.len() >= i + 6 && &buf[i..i + 6] == b"stream" {
            i += 6;
            if i < buf.len() && buf[i] == b'\r' {
                i += 1;
            }
            if i < buf.len() && buf[i] == b'\n' {
                i += 1;
            }
            return Ok(i as u64);
        }
        i += 1;
    }
    Err("keyword 'stream' no encontrado".into())
}

/// Parsea una tabla xref clásica que empieza en `off`.
///
/// La tabla puede superar la ventana inicial de 256 KB (documentos antiguos
/// con decenas de miles de objetos: ~20 bytes por entrada), así que si aún
/// no se ha alcanzado la palabra `trailer` se expande el buffer enganchando
/// bloques (duplicando) hasta encontrarla o llegar al final del fichero.
/// La región entre startxref y trailer es ASCII puro (entradas + keywords),
/// así que buscar `trailer` ahí es seguro.
fn parse_classic_xref(file: &mut File, off: u64, file_len: u64) -> Result<XrefSection> {
    const MAX_TABLE: u64 = 64 * 1024 * 1024;
    let mut buf = read_at(file, off, 256 * 1024)?;
    while !buf.windows(7).any(|w| w == b"trailer") {
        let have = buf.len() as u64;
        if off + have >= file_len {
            break;
        }
        if have >= MAX_TABLE {
            return Err("tabla xref clásica demasiado grande (>64 MB)".into());
        }
        let want = std::cmp::min(file_len - off - have, have);
        let mut more = read_at(file, off + have, want as usize)?;
        if more.is_empty() {
            break;
        }
        buf.append(&mut more);
    }
    let mut i = 4; // saltar "xref"
    let mut entries = BTreeMap::new();
    let mut trailer_dict: Option<Vec<u8>> = None;

    loop {
        skip_ws_comments(&buf, &mut i);
        if i >= buf.len() {
            break;
        }
        if buf.len() >= i + 7 && &buf[i..i + 7] == b"trailer" {
            i += 7;
            skip_ws_comments(&buf, &mut i);
            let ds = i;
            let db = extract_dict_bytes(&buf[ds..])?;
            trailer_dict = Some(db);
            break;
        }
        // Subsección: "start count"
        let mut nums = Vec::new();
        while nums.len() < 2 && i < buf.len() {
            skip_ws_comments(&buf, &mut i);
            if i >= buf.len() {
                break;
            }
            let ts = i;
            while i < buf.len() && buf[i].is_ascii_digit() {
                i += 1;
            }
            if i > ts {
                if let Ok(n) = std::str::from_utf8(&buf[ts..i]) {
                    if let Ok(v) = n.parse::<u64>() {
                        nums.push(v);
                    }
                }
            } else {
                i += 1;
            }
        }
        if nums.len() < 2 {
            break;
        }
        let (start, count) = (nums[0], nums[1]);
        for r in 0..count {
            skip_ws_comments(&buf, &mut i);
            if i + 18 > buf.len() {
                break;
            }
            // formato: "########## ##### f/n" + 2 bytes EOL
            let es = i;
            let mut p = es;
            while p < buf.len() && buf[p].is_ascii_digit() {
                p += 1;
            }
            let offset_str = std::str::from_utf8(&buf[es..p]).unwrap_or("");
            p += 1;
            while p < buf.len() && buf[p].is_ascii_digit() {
                p += 1;
            }
            p += 1;
            let kind = if p < buf.len() { buf[p] } else { b'f' };
            p += 1;
            // Saltar EOL de 2 bytes (o los que haya)
            while p < buf.len() && (buf[p] == b'\n' || buf[p] == b'\r' || buf[p] == b' ') && p < es + 20 {
                p += 1;
            }
            i = p;
            let obj_num = start + r;
            let entry = if kind == b'n' {
                match offset_str.parse::<u64>() {
                    Ok(o) if o > 0 => XrefEntry::Offset(o),
                    _ => XrefEntry::Free,
                }
            } else {
                XrefEntry::Free
            };
            entries.insert(obj_num as u32, entry);
        }
    }

    let (root, info, id, size, encrypted, prev) = match trailer_dict {
        Some(db) => {
            let dict = parse_dict(&db)?;
            let get_num = |key: &[u8]| -> Option<u64> {
                dict.iter()
                    .find(|(k, _)| k == key)
                    .and_then(|(_, v)| first_num(v))
            };
            (
                get_num(b"Root").map(|x| x as u32),
                get_num(b"Info").map(|x| x as u32),
                dict.iter().find(|(k, _)| k == b"ID").map(|(_, v)| v.clone()),
                get_num(b"Size").unwrap_or(0) as u32,
                dict.iter().any(|(k, _)| k == b"Encrypt"),
                get_num(b"Prev"),
            )
        }
        None => (None, None, None, 0, false, None),
    };

    Ok(XrefSection {
        entries,
        root,
        info,
        id,
        size,
        encrypted,
        prev,
    })
}

fn load_objstm(file: &mut File, entries: &BTreeMap<u32, XrefEntry>, stm_num: u32) -> Result<ObjStm> {
    let entry = entries
        .get(&stm_num)
        .cloned()
        .ok_or_else(|| format!("ObjStm {} no está en el xref", stm_num))?;
    let off = match entry {
        XrefEntry::Offset(o) => o,
        _ => return Err(format!("ObjStm {} no es un objeto directo", stm_num).into()),
    };
    let buf = read_at(file, off, 512 * 1024)?;
    let dict_start = buf
        .iter()
        .position(|&c| c == b'<')
        .ok_or("ObjStm sin diccionario")?;
    let dict_bytes = extract_dict_bytes(&buf[dict_start..])?;
    let dict = parse_dict(&dict_bytes)?;
    let get_num = |key: &[u8]| -> Option<u64> {
        dict.iter().find(|(k, _)| k == key).and_then(|(_, v)| first_num(v))
    };
    let n = get_num(b"N").ok_or("ObjStm sin /N")? as usize;
    let first = get_num(b"First").ok_or("ObjStm sin /First")? as usize;
    let length = get_num(b"Length").ok_or("ObjStm sin /Length")?;
    // ¡stream_off es relativo a buf, que empieza en off!
    let stream_off = find_stream_keyword(&buf, dict_start + dict_bytes.len())?;
    let raw = read_at(file, off + stream_off, length as usize)?;
    let mut predictor = get_num(b"Predictor");
    let mut columns = get_num(b"Columns");
    if let Some(dp) = dict.iter().find(|(k, _)| k == b"DecodeParms").map(|(_, v)| v.clone()) {
        if let Ok(dp_bytes) = extract_dict_bytes(&dp) {
            if let Ok(dp_dict) = parse_dict(&dp_bytes) {
                let dp_num = |k: &[u8]| -> Option<u64> {
                    dp_dict.iter().find(|(kk, _)| kk == k).and_then(|(_, v)| first_num(v))
                };
                predictor = predictor.or_else(|| dp_num(b"Predictor"));
                columns = columns.or_else(|| dp_num(b"Columns"));
            }
        }
    }
    let predictor = predictor.unwrap_or(1);
    let columns = columns.unwrap_or(1);
    let filter = dict.iter().find(|(k, _)| k == b"Filter").map(|(_, v)| v.clone());
    let data = match filter.as_deref() {
        Some(f) if String::from_utf8_lossy(f).contains("FlateDecode") => {
            inflate(&raw, predictor as u32, columns as u32)
                .map_err(|e| format!("ObjStm {} @{} (length {}): {}", stm_num, stream_off, length, e))?
        }
        Some(f) => {
            return Err(format!(
                "filtro de ObjStm no soportado: {}",
                String::from_utf8_lossy(f)
            )
            .into())
        }
        None => raw,
    };

    // Cabecera: pares (número, offset) dentro de los datos, en orden de cabecera
    // (ese orden es el índice que usa el xref tipo 2).
    let header = &data[..std::cmp::min(first, data.len())];
    let toks: Vec<&[u8]> = header
        .split(|&c| c.is_ascii_whitespace())
        .filter(|t| !t.is_empty())
        .collect();
    let mut header_order: Vec<(u32, usize)> = Vec::new();
    let mut k = 0;
    while k + 1 < toks.len() && header_order.len() < n {
        let num: u32 = std::str::from_utf8(toks[k])
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(u32::MAX);
        let start: usize = std::str::from_utf8(toks[k + 1])
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        header_order.push((num, start));
        k += 2;
    }
    // Fin de cada objeto = offset del siguiente en la cabecera, o fin de datos.
    // Los offsets del ObjStm son relativos al inicio de los objetos (first),
    // no al inicio de los datos descomprimidos: se suman aquí para que todos
    // los consumidores usen offsets absolutos sobre `data`.
    let ordered: Vec<(u32, usize, usize)> = header_order
        .iter()
        .enumerate()
        .map(|(idx, (num, start))| {
            let s = first + *start;
            let end = if idx + 1 < header_order.len() {
                first + header_order[idx + 1].1
            } else {
                data.len()
            };
            (*num, s, end.saturating_sub(s))
        })
        .collect();

    Ok(ObjStm { data, ordered })
}

/// Recorre el árbol de páginas recolectando páginas en orden.
fn walk_page_tree(
    file: &mut File,
    doc: &PdfDocument,
    _node_num: u32,
    kids_val: &[u8],
    out: &mut Vec<PageInfo>,
    depth: u32,
) -> Result<()> {
    if depth > 64 {
        return Err("árbol de páginas demasiado profundo".into());
    }
    if out.len() > 100_000 {
        return Err("demasiadas páginas (>100000)".into());
    }
    for kid in extract_ref_list(kids_val) {
        let dict = doc.read_dict(file, kid)?;
        let typ = dict.iter().find(|(k, _)| k == b"Type").map(|(_, v)| v.clone());
        let is_page = match &typ {
            Some(t) => t == b"/Page",
            None => {
                // Sin /Type: si tiene /Kids es un nodo, si no es una página
                !dict.iter().any(|(k, _)| k == b"Kids")
            }
        };
        if is_page {
            let info = build_page_info(doc, file, kid, dict)?;
            out.push(info);
        } else {
            let kids = dict
                .iter()
                .find(|(k, _)| k == b"Kids")
                .map(|(_, v)| v.clone())
                .ok_or_else(|| format!("nodo {} sin /Kids", kid))?;
            walk_page_tree(file, doc, kid, &kids, out, depth + 1)?;
        }
    }
    Ok(())
}

fn build_page_info(
    doc: &PdfDocument,
    file: &mut File,
    num: u32,
    dict: Vec<(Vec<u8>, Vec<u8>)>,
) -> Result<PageInfo> {
    // Validar que la página existe en el xref
    if !doc.entries.contains_key(&num) {
        return Err(format!("página {} fuera del xref", num).into());
    }

    // Cadena de ancestros vía /Parent, de más cercano a más lejano
    // (con protection contra ciclos).
    let mut chain: Vec<Vec<(Vec<u8>, Vec<u8>)>> = Vec::new();
    let mut visited = BTreeSet::new();
    visited.insert(num);
    let mut current = dict.clone();
    loop {
        let parent_ref = current
            .iter()
            .find(|(k, _)| k == b"Parent")
            .map(|(_, v)| v.clone());
        match parent_ref.and_then(|p| extract_ref_num(&p)) {
            Some(pnum) if !visited.contains(&pnum) => {
                visited.insert(pnum);
                let d = doc.read_dict(file, pnum)?;
                chain.push(d.clone());
                current = d;
            }
            _ => break,
        }
    }

    // Claves heredables: la página manda; si no, el ancestro más cercano.
    let own_keys: BTreeSet<Vec<u8>> = dict.iter().map(|(k, _)| k.clone()).collect();
    let mut inherited: Vec<(Vec<u8>, Vec<u8>)> = Vec::new();
    let mut effective_mediabox: Option<[f64; 4]> = None;
    for key in [b"Resources".as_slice(), b"CropBox", b"Rotate", b"MediaBox"] {
        if own_keys.contains(key) {
            if key == b"MediaBox" {
                effective_mediabox = find_box(&dict, b"MediaBox");
            }
            continue;
        }
        for anc in &chain {
            if let Some((_, v)) = anc.iter().find(|(k, _)| k == key) {
                if key == b"MediaBox" {
                    effective_mediabox = parse_box(v);
                }
                inherited.push((key.to_vec(), v.clone()));
                break;
            }
        }
    }

    let mediabox = effective_mediabox
        .ok_or_else(|| format!("página {} sin MediaBox resolvible", num))?;

    Ok(PageInfo {
        dict,
        mediabox,
        inherited,
    })
}

fn find_box(dict: &[(Vec<u8>, Vec<u8>)], key: &[u8]) -> Option<[f64; 4]> {
    dict.iter()
        .find(|(k, _)| k == key)
        .and_then(|(_, v)| parse_box(v))
}

fn parse_box(val: &[u8]) -> Option<[f64; 4]> {
    let s = String::from_utf8_lossy(val);
    let inner = s.trim_matches(|c| c == '[' || c == ']');
    let nums: Vec<f64> = inner
        .split_whitespace()
        .filter_map(|t| t.parse().ok())
        .collect();
    if nums.len() == 4 {
        Some([nums[0], nums[1], nums[2], nums[3]])
    } else {
        None
    }
}
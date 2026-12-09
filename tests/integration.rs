//! Tests de integración del movedor de páginas.
//!
//! 1. Paridad del algoritmo de reordenación con el bloque LITERAL de la
//!    app original ("Mover paginas Cortadas PDF.py"), verificado contra
//!    python3.
//! 2. PDF sintético de 12 páginas con xref clásico, árbol anidado
//!    (nodo intermedio) y herencia (MediaBox, Resources, Rotate):
//!    orden por grupos de 4, materialización de herencia, streams intactos.
//! 3. PDF con xref STREAM + ObjStm (diccionarios de página comprimidos).
//! 4. Mensajes de validación y nombre de salida: paridad exacta.
//! 5. Tabla xref clásica mayor que la ventana inicial de 256 KB (regresión
//!    de "trailer sin /Root" en documentos antiguos con decenas de miles de
//!    objetos).

use mover_paginas_2027::pdf;
use mover_paginas_2027::pdf::mover::{
    calcular_orden, output_path_for, validar, MSG_ENTEROS, MSG_INICIO, MSG_MULTIPLO, MSG_RANGO,
};
use mover_paginas_2027::pdf::parse::{
    analyze_object, extract_ref_num, load_document, ObjSpan, XrefEntry,
};
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

fn write_tmp(name: &str, data: &[u8]) -> PathBuf {
    let p = std::env::temp_dir().join(format!("mover_pdf_test_{}", name));
    fs::write(&p, data).unwrap();
    p
}

fn get_key(dict: &[(Vec<u8>, Vec<u8>)], key: &[u8]) -> Option<Vec<u8>> {
    dict.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone())
}

fn parse_nums(val: &[u8]) -> Vec<f64> {
    String::from_utf8_lossy(val)
        .trim_matches(|c| c == '[' || c == ']')
        .split_whitespace()
        .filter_map(|t| t.parse().ok())
        .collect()
}

/// Lee el stream crudo de un objeto directo (los streams de tests nunca
/// llevan /Length indirecto).
fn stream_bytes(doc: &pdf::parse::PdfDocument, f: &mut fs::File, num: u32) -> Vec<u8> {
    let off = match doc.entries.get(&num) {
        Some(XrefEntry::Offset(o)) => *o,
        _ => panic!("obj {} no es un objeto directo", num),
    };
    let win = pdf::parse::read_at(f, off, 16 * 1024).unwrap();
    let mut rl = |_r: u32| -> pdf::parse::Result<u64> {
        Err(pdf::parse::Error::new("/Length indirecto no esperados en tests"))
    };
    match analyze_object(&win, num, &mut rl).unwrap() {
        ObjSpan::Stream { struct_end, length } => {
            let mut buf = vec![0u8; length as usize];
            f.seek(SeekFrom::Start(off + struct_end as u64)).unwrap();
            f.read_exact(&mut buf).unwrap();
            buf
        }
        ObjSpan::Fits(_) => panic!("obj {} sin stream", num),
    }
}

/// Orden de páginas de un PDF de salida, medido por los marcadores
/// "MARK-NN" de sus streams de contenido (prueba que las referencias
/// /Contents siguen siendo válidas y el contenido intacto).
fn orden_de_marcadores(path: &Path) -> Vec<usize> {
    let doc = load_document(path).unwrap();
    let mut f = fs::File::open(path).unwrap();
    doc.pages
        .iter()
        .map(|p| {
            let contents = get_key(&p.dict, b"Contents").expect("página sin /Contents");
            let num = extract_ref_num(&contents).expect("/Contents sin referencia");
            let bytes = stream_bytes(&doc, &mut f, num);
            let s = String::from_utf8_lossy(&bytes);
            s.trim()
                .strip_prefix("MARK-")
                .and_then(|t| t.parse::<usize>().ok())
                .unwrap_or_else(|| panic!("marcado ilegible: {:?}", s))
        })
        .collect()
}

/// PDF de 12 páginas con xref clásico:
/// - páginas 1-4 viven en un nodo intermedio (obj 3) y HEREDAN MediaBox,
///   Resources y Rotate 90;
/// - páginas 5-12 tienen MediaBox/Resources propios;
/// - cada página tiene un stream de contenido con marcador único MARK-NN
///   (página k <-> stream 16+k).
fn build_pdf_12_paginas() -> Vec<u8> {
    let mut objs: Vec<Vec<u8>> = vec![Vec::new(); 29]; // índices 1..=28
    objs[1] = b"<</Type /Catalog /Pages 2 0 R>>\n".to_vec();
    objs[2] = b"<</Type /Pages /Kids [3 0 R 8 0 R] /Count 12>>\n".to_vec();
    objs[3] = b"<</Type /Pages /Parent 2 0 R /Kids [4 0 R 5 0 R 6 0 R 7 0 R] /Count 4 /MediaBox [0 0 300 200] /Resources <</Font <<>>>> /Rotate 90>>\n".to_vec();
    for k in 0..4 {
        // páginas 1-4: objetos 4..7, streams 17..20
        objs[4 + k] = format!("<</Type /Page /Parent 3 0 R /Contents {} 0 R>>\n", 17 + k)
            .into_bytes();
    }
    let kids_b: Vec<String> = (9..=16).map(|n| format!("{} 0 R", n)).collect();
    objs[8] = format!(
        "<</Type /Pages /Parent 2 0 R /Kids [{}] /Count 8>>\n",
        kids_b.join(" ")
    )
    .into_bytes();
    for k in 0..8 {
        // páginas 5-12: objetos 9..16, streams 21..28
        objs[9 + k] = format!(
            "<</Type /Page /Parent 8 0 R /Contents {} 0 R /MediaBox [0 0 300 200] /Resources <<>>>>\n",
            21 + k
        )
        .into_bytes();
    }
    for k in 1..=12 {
        objs[16 + k] = format!("<</Length 7>>\nstream\nMARK-{:02}\nendstream\n", k).into_bytes();
    }

    let mut out = b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut offsets: Vec<u64> = vec![0; 29];
    for num in 1..=28 {
        offsets[num] = out.len() as u64;
        out.extend_from_slice(format!("{} 0 obj\n", num).as_bytes());
        out.extend_from_slice(&objs[num]);
        out.extend_from_slice(b"endobj\n");
    }
    let xref_off = out.len();
    out.extend_from_slice(b"xref\n0 29\n");
    out.extend_from_slice(b"0000000000 65535 f \n");
    for num in 1..=28 {
        out.extend_from_slice(format!("{:010} 00000 n \n", offsets[num]).as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<</Size 29/Root 1 0 R>>\nstartxref\n{}\n%%EOF\n",
            xref_off
        )
        .as_bytes(),
    );
    out
}

fn zlib(data: &[u8]) -> Vec<u8> {
    use flate2::write::ZlibEncoder;
    use flate2::Compression;
    use std::io::Write;
    let mut e = ZlibEncoder::new(Vec::new(), Compression::default());
    e.write_all(data).unwrap();
    e.finish().unwrap()
}

/// PDF de 4 páginas SIN xref clásico: xref STREAM (Flate) + diccionarios
/// de las páginas 1-2 dentro de un ObjStm (Flate). Las páginas 1-2
/// heredan MediaBox/Resources del raíz; las 3-4 los tienen propios.
/// Marcadores: página k <-> stream (5, 6, 9, 10)[k-1].
fn build_pdf_objstm() -> Vec<u8> {
    let mut out = b"%PDF-1.5\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut offs: std::collections::BTreeMap<u32, u64> = Default::default();

    let put = |out: &mut Vec<u8>, offs: &mut std::collections::BTreeMap<u32, u64>, num: u32, body: &[u8]| {
        offs.insert(num, out.len() as u64);
        out.extend_from_slice(format!("{} 0 obj\n", num).as_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    };

    put(&mut out, &mut offs, 1, b"<</Type /Catalog /Pages 2 0 R>>");
    put(
        &mut out,
        &mut offs,
        2,
        b"<</Type /Pages /Kids [3 0 R 4 0 R 7 0 R 8 0 R] /Count 4 /MediaBox [0 0 100 100] /Resources <<>>>>",
    );
    put(&mut out, &mut offs, 5, b"<</Length 7>>\nstream\nMARK-01\nendstream");
    put(&mut out, &mut offs, 6, b"<</Length 7>>\nstream\nMARK-02\nendstream");
    put(
        &mut out,
        &mut offs,
        7,
        b"<</Type /Page /Parent 2 0 R /Contents 9 0 R /MediaBox [0 0 100 100] /Resources <<>>>>",
    );
    put(
        &mut out,
        &mut offs,
        8,
        b"<</Type /Page /Parent 2 0 R /Contents 10 0 R /MediaBox [0 0 100 100] /Resources <<>>>>",
    );
    put(&mut out, &mut offs, 9, b"<</Length 7>>\nstream\nMARK-03\nendstream");
    put(&mut out, &mut offs, 10, b"<</Length 7>>\nstream\nMARK-04\nendstream");

    // Obj 11: ObjStm con las páginas 1-2 (objetos 3 y 4)
    let body3 = b"<< /Type /Page /Parent 2 0 R /Contents 5 0 R >>";
    let body4 = b"<< /Type /Page /Parent 2 0 R /Contents 6 0 R >>";
    let header = format!("3 0 4 {} ", body3.len());
    let first = header.len();
    let mut data = header.into_bytes();
    data.extend_from_slice(body3);
    data.extend_from_slice(body4);
    let stm = zlib(&data);
    let objstm_body = format!(
        "<</Type /ObjStm /N 2 /First {} /Length {} /Filter /FlateDecode>>\nstream\n",
        first,
        stm.len()
    );
    offs.insert(11, out.len() as u64);
    out.extend_from_slice(format!("11 0 obj\n{}", objstm_body).as_bytes());
    out.extend_from_slice(&stm);
    out.extend_from_slice(b"\nendstream\nendobj\n");

    // Obj 12: xref stream (W [1 2 1], Index [0 12])
    let mut rows: Vec<u8> = Vec::new();
    rows.extend_from_slice(&[0, 0, 0, 0]); // obj 0: libre
    for num in [1u32, 2] {
        let off = offs[&num];
        rows.extend_from_slice(&[1, (off >> 8) as u8, off as u8, 0]);
    }
    // objs 3 y 4: dentro del ObjStm 11 (índices de cabecera 0 y 1)
    rows.extend_from_slice(&[2, 0, 11, 0]);
    rows.extend_from_slice(&[2, 0, 11, 1]);
    for num in [5u32, 6, 7, 8, 9, 10, 11] {
        let off = offs[&num];
        rows.extend_from_slice(&[1, (off >> 8) as u8, off as u8, 0]);
    }
    let xr = zlib(&rows);
    let xref_off = out.len() as u64;
    out.extend_from_slice(
        format!(
            "12 0 obj\n<</Type /XRef /W [1 2 1] /Index [0 12] /Root 1 0 R /Size 12 /Filter /FlateDecode /Length {}>>\nstream\n",
            xr.len()
        )
        .as_bytes(),
    );
    out.extend_from_slice(&xr);
    out.extend_from_slice(
        format!("\nendstream\nendobj\nstartxref\n{}\n%%EOF\n", xref_off).as_bytes(),
    );
    out
}

// ---------------------------------------------------------------------------
// Paridad del algoritmo con la app original
// ---------------------------------------------------------------------------

#[test]
fn algoritmo_orden_paridad_python() {
    // Valores esperados: salida de ejecutar el bloque LITERAL de
    // 'Mover paginas Cortadas PDF.py' con python3 (verificado el 2026-12-08).
    // Incluye rangos que la app rechazaría (no múltiplos de 4) para probar
    // que el bucle es una traducción literal, no una aproximación.
    let casos: &[(usize, usize, &[usize])] = &[
        (1, 4, &[1, 4, 2, 3, 5, 6, 7, 8, 9, 10, 11, 12]),
        (5, 8, &[1, 2, 3, 4, 5, 8, 6, 7, 9, 10, 11, 12]),
        (9, 12, &[1, 2, 3, 4, 5, 6, 7, 8, 9, 12, 10, 11]),
        (1, 8, &[1, 4, 2, 3, 5, 8, 6, 7, 9, 10, 11, 12]),
        (5, 12, &[1, 2, 3, 4, 5, 8, 6, 7, 9, 12, 10, 11]),
        (1, 12, &[1, 4, 2, 3, 5, 8, 6, 7, 9, 12, 10, 11]),
        (2, 6, &[1, 2, 5, 3, 4, 6, 9, 7, 8, 10, 11, 12]),
        (6, 10, &[1, 2, 3, 4, 5, 6, 9, 7, 8, 10, 11, 12]),
        (3, 7, &[1, 2, 3, 6, 4, 5, 7, 10, 8, 9, 11, 12]),
        (4, 9, &[1, 2, 3, 4, 7, 5, 6, 8, 11, 9, 10, 12]),
        (8, 12, &[1, 2, 3, 4, 5, 6, 7, 8, 11, 9, 10, 12]),
        (2, 10, &[1, 2, 5, 3, 4, 6, 9, 7, 8, 10, 11, 12]),
        (2, 5, &[1, 2, 5, 3, 4, 6, 7, 8, 9, 10, 11, 12]),
        (4, 7, &[1, 2, 3, 4, 7, 5, 6, 8, 9, 10, 11, 12]),
        (7, 10, &[1, 2, 3, 4, 5, 6, 7, 10, 8, 9, 11, 12]),
        (3, 10, &[1, 2, 3, 6, 4, 5, 7, 10, 8, 9, 11, 12]),
        (3, 6, &[1, 2, 3, 6, 4, 5, 7, 8, 9, 10, 11, 12]),
        (6, 9, &[1, 2, 3, 4, 5, 6, 9, 7, 8, 10, 11, 12]),
        (2, 9, &[1, 2, 5, 3, 4, 6, 9, 7, 8, 10, 11, 12]),
        (4, 11, &[1, 2, 3, 4, 7, 5, 6, 8, 11, 9, 10, 12]),
    ];
    for &(inicio, fin, esperado) in casos {
        let orden: Vec<usize> = calcular_orden(12, inicio, fin).iter().map(|x| x + 1).collect();
        assert_eq!(orden, esperado, "caso ({}, {})", inicio, fin);
    }
}

#[test]
fn validacion_mensajes_exactos() {
    // Orden y texto de las comprobaciones de mover_paginas() del original
    assert_eq!(validar("a", "4", 12), Err(MSG_ENTEROS.to_string()));
    assert_eq!(validar("", "4", 12), Err(MSG_ENTEROS.to_string()));
    assert_eq!(validar("1", "x", 12), Err(MSG_ENTEROS.to_string()));
    assert_eq!(validar("0", "4", 12), Err(MSG_RANGO.to_string()));
    assert_eq!(validar("1", "0", 12), Err(MSG_RANGO.to_string()));
    assert_eq!(validar("1", "13", 12), Err(MSG_RANGO.to_string()));
    assert_eq!(validar("1", "4", 3), Err(MSG_RANGO.to_string()));
    assert_eq!(validar("5", "5", 12), Err(MSG_INICIO.to_string()));
    assert_eq!(validar("7", "4", 12), Err(MSG_INICIO.to_string()));
    assert_eq!(validar("1", "3", 12), Err(MSG_MULTIPLO.to_string()));
    assert_eq!(validar("2", "6", 12), Err(MSG_MULTIPLO.to_string()));
    // Rango desplazado válido (2..5 son 4 páginas) y con espacios
    assert_eq!(validar("2", "5", 12), Ok((2, 5)));
    assert_eq!(validar(" 3 ", "6", 12), Ok((3, 6)));
    assert_eq!(validar("1", "12", 12), Ok((1, 12)));
}

#[test]
fn nombre_salida_movido() {
    // os.path.splitext + "_movido" de la app original
    assert_eq!(
        output_path_for(Path::new("/a/b/ejemplo.pdf")),
        PathBuf::from("/a/b/ejemplo_movido.pdf")
    );
    assert_eq!(
        output_path_for(Path::new("/a/b/a.b.pdf")),
        PathBuf::from("/a/b/a.b_movido.pdf")
    );
    assert_eq!(
        output_path_for(Path::new("/x/sin_ext")),
        PathBuf::from("/x/sin_ext_movido")
    );
    assert_eq!(
        output_path_for(Path::new("rel.pdf")),
        PathBuf::from("rel_movido.pdf")
    );
}

// ---------------------------------------------------------------------------
// Movimiento completo sobre PDFs sintéticos
// ---------------------------------------------------------------------------

#[test]
fn sintetico_12_paginas_movimiento_completo() {
    let src = write_tmp("mover12.pdf", &build_pdf_12_paginas());
    let out = output_path_for(&src); // <tmp>/mover_pdf_test_mover12_movido.pdf
    let _ = fs::remove_file(&out);
    let tam_antes = fs::metadata(&src).unwrap().len();

    let mut progreso = 0;
    let ruta = pdf::move_pages(&src, 1, 12, |done, total| {
        assert_eq!(total, 12);
        assert!(done <= 12);
        progreso = done;
    });
    let ruta = ruta.unwrap();
    assert_eq!(progreso, 12);
    assert_eq!(Path::new(&ruta), out, "la salida va junto al original");

    // Orden tras mover (1,12): grupos (1,4,2,3) (5,8,6,7) (9,12,10,11)
    let orden = orden_de_marcadores(&out);
    assert_eq!(orden, vec![1, 4, 2, 3, 5, 8, 6, 7, 9, 12, 10, 11]);

    // Herencia materializada: las páginas 1-4 (nodo intermedio con
    // MediaBox, Resources y Rotate 90) llevan todo explícito en su
    // diccionario nuevo, y el /Parent apunta al raíz nuevo.
    let doc_out = load_document(&out).unwrap();
    for slot in [0usize, 1, 2, 3] {
        let d = &doc_out.pages[slot].dict;
        let mb = get_key(d, b"MediaBox").expect("MediaBox materializado");
        let nums = parse_nums(&mb);
        for (a, b) in nums.iter().zip([0.0, 0.0, 300.0, 200.0].iter()) {
            assert!((a - b).abs() < 1e-6, "slot {}: MediaBox {:?}", slot, nums);
        }
        assert!(get_key(d, b"Resources").is_some(), "slot {}: Resources", slot);
        let rot = get_key(d, b"Rotate").map(|v| parse_nums(&v)[0]);
        assert_eq!(rot, Some(90.0), "slot {}: Rotate heredado", slot);
        let parent_val = get_key(d, b"Parent").unwrap();
        let parent = String::from_utf8_lossy(&parent_val);
        assert!(parent.ends_with('R'), "slot {}: Parent {:?}", slot, parent);
    }

    // Cada stream MARK aparece exactamente una vez (contenido intacto)
    let bytes_out = fs::read(&out).unwrap();
    for k in 1..=12 {
        let m = format!("MARK-{:02}", k);
        let veces = bytes_out
            .windows(m.len())
            .filter(|w| *w == m.as_bytes())
            .count();
        assert_eq!(veces, 1, "{} aparece {} veces", m, veces);
    }

    // Parser estricto (lopdf) carga la salida
    let doc_lopdf = lopdf::Document::load(&out);
    assert!(doc_lopdf.is_ok(), "lopdf no carga la salida: {:?}", doc_lopdf.err());
    assert_eq!(doc_lopdf.unwrap().get_pages().len(), 12);

    // La entrada NO se modificó
    assert_eq!(fs::metadata(&src).unwrap().len(), tam_antes);
    let _ = fs::remove_file(&src);
    let _ = fs::remove_file(&out);
}

/// Regresión del error 109 de Acrobat: la salida del movedor debe separar
/// cada objeto copiado del siguiente con un blanco. Si "endobj" queda
/// pegado al número del objeto siguiente ("endobj3 0 obj"), el tokenizador
/// lee "endobj3" como una sola palabra desconocida (los dígitos no son
/// separadores) y Acrobat rechaza el documento. Los streams de test llevan
/// marcadores "MARK-NN", sin la palabra "endobj".
#[test]
fn sintetico_movido_sepura_endobj_del_siguiente_objeto() {
    let src = write_tmp("mover_sep.pdf", &build_pdf_12_paginas());
    let out = output_path_for(&src);
    let _ = fs::remove_file(&out);

    pdf::mover::move_pages(&src, 1, 4, |_, _| {}).unwrap();

    let data = fs::read(&out).unwrap();
    let mut pegados = 0;
    for (i, w) in data.windows(6).enumerate() {
        if w == b"endobj" {
            if let Some(&c) = data.get(i + 6) {
                if !c.is_ascii_whitespace() {
                    pegados += 1;
                }
            }
        }
    }
    assert_eq!(
        pegados, 0,
        "hay {} 'endobj' pegados al objeto siguiente (falta separador)",
        pegados
    );

    let _ = fs::remove_file(&src);
    let _ = fs::remove_file(&out);
}

#[test]
fn sintetico_varios_rangos() {
    let src = write_tmp("mover12b.pdf", &build_pdf_12_paginas());
    let out = output_path_for(&src);
    let casos = [
        (1usize, 4usize, vec![1, 4, 2, 3, 5, 6, 7, 8, 9, 10, 11, 12]),
        (5, 8, vec![1, 2, 3, 4, 5, 8, 6, 7, 9, 10, 11, 12]),
        (9, 12, vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 12, 10, 11]),
        (2, 5, vec![1, 2, 5, 3, 4, 6, 7, 8, 9, 10, 11, 12]),
        (3, 10, vec![1, 2, 3, 6, 4, 5, 7, 10, 8, 9, 11, 12]),
        (4, 11, vec![1, 2, 3, 4, 7, 5, 6, 8, 11, 9, 10, 12]),
    ];
    for (inicio, fin, esperado) in casos.iter() {
        let _ = fs::remove_file(&out);
        pdf::move_pages(&src, *inicio, *fin, |_, _| {}).unwrap();
        let orden = orden_de_marcadores(&out);
        assert_eq!(&orden, esperado, "caso ({}, {})", inicio, fin);
    }
    let _ = fs::remove_file(&src);
    let _ = fs::remove_file(&out);
}

#[test]
fn objstm_xref_stream_movimiento() {
    let src = write_tmp("mover_objstm.pdf", &build_pdf_objstm());
    let out = output_path_for(&src);
    let _ = fs::remove_file(&out);

    pdf::move_pages(&src, 1, 4, |_, _| {}).unwrap();

    // (1,4) -> grupo (1,4,2,3)
    let orden = orden_de_marcadores(&out);
    assert_eq!(orden, vec![1, 4, 2, 3]);

    // Las páginas 1 y 2 (diccionarios dentro del ObjStm, con MediaBox y
    // Resources heredados del raíz) deben llevarlos materializado.
    // Orden de salida [1,4,2,3]: los slots 0 y 2 son las páginas 1 y 2.
    let doc_out = load_document(&out).unwrap();
    for slot in [0usize, 2] {
        let d = &doc_out.pages[slot].dict;
        assert!(get_key(d, b"MediaBox").is_some(), "slot {}: MediaBox", slot);
        assert!(get_key(d, b"Resources").is_some(), "slot {}: Resources", slot);
    }

    let doc_lopdf = lopdf::Document::load(&out);
    assert!(doc_lopdf.is_ok(), "lopdf: {:?}", doc_lopdf.err());
    assert_eq!(doc_lopdf.unwrap().get_pages().len(), 4);

    let _ = fs::remove_file(&src);
    let _ = fs::remove_file(&out);
}

#[test]
fn motor_rechaza_rango_invalido() {
    let src = write_tmp("mover12c.pdf", &build_pdf_12_paginas());
    let out = output_path_for(&src);

    let e = pdf::move_pages(&src, 1, 3, |_, _| {}).unwrap_err();
    assert_eq!(e.to_string(), MSG_MULTIPLO);
    let e = pdf::move_pages(&src, 0, 4, |_, _| {}).unwrap_err();
    assert_eq!(e.to_string(), MSG_RANGO);
    let e = pdf::move_pages(&src, 5, 5, |_, _| {}).unwrap_err();
    assert_eq!(e.to_string(), MSG_INICIO);
    assert!(!out.exists(), "no debe crearse salida en errores");
    let _ = fs::remove_file(&src);
}

#[test]
fn pdf_corrupto_error_legible() {
    let src = write_tmp("mover_corrupto.pdf", b"%PDF-1.4\nesto no es un pdf valido\n");
    let out = output_path_for(&src);
    let result = pdf::move_pages(&src, 1, 4, |_, _| {});
    assert!(result.is_err());
    let msg = result.unwrap_err().to_string();
    assert!(!msg.is_empty(), "el error debe tener mensaje legible");
    eprintln!("error legible para PDF corrupto: {}", msg);
    let _ = fs::remove_file(&src);
    let _ = fs::remove_file(&out);
}

/// PDF con tabla xref clásica VÁLIDA de 15.000 entradas (~300 KB): supera la
/// ventana inicial de 256 KB. Regresión de "trailer sin /Root" en documentos
/// antiguos con decenas de miles de objetos.
fn build_big_xref_pdf() -> PathBuf {
    let objs: Vec<Vec<u8>> = vec![
        b"1 0 obj\n<</Type/Catalog/Pages 2 0 R>>\nendobj\n".to_vec(),
        b"2 0 obj\n<</Type/Pages/Kids[3 0 R]/Count 1/MediaBox[0 0 200 100]/Resources<<>>>>\nendobj\n".to_vec(),
        b"3 0 obj\n<</Type/Page/Parent 2 0 R/Contents 4 0 R>>\nendobj\n".to_vec(),
        b"4 0 obj\n<</Length 5>>\nstream\nHELLO\nendstream\nendobj\n".to_vec(),
    ];

    let mut out = b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut offsets = Vec::new();
    for obj in &objs {
        offsets.push(out.len() as u64);
        out.extend_from_slice(obj);
    }
    let xref_off = out.len() as u64;
    const N: u64 = 15_000; // 15.000 x 20 bytes ≈ 300 KB > ventana de 256 KB
    out.extend_from_slice(format!("xref\n0 {}\n", N).as_bytes());
    out.extend_from_slice(b"0000000000 65535 f \n"); // obj 0: libre
    for off in &offsets {
        out.extend_from_slice(format!("{:010} 00000 n \n", off).as_bytes());
    }
    for _ in (objs.len() as u64 + 1)..N {
        out.extend_from_slice(b"0000000000 65535 f \n"); // objetos inexistentes: libres
    }
    out.extend_from_slice(
        format!("trailer\n<</Root 1 0 R /Size {} >>\nstartxref\n{}\n%%EOF\n", N, xref_off)
            .as_bytes(),
    );
    write_tmp("big_xref.pdf", &out)
}

#[test]
fn sintetico_xref_clasico_grande_carga() {
    let src = build_big_xref_pdf();
    let doc = load_document(&src).expect("PDF con tabla xref grande debe cargar");
    assert_eq!(doc.entries.len(), 15_000, "toda la tabla debe leerse, no solo la ventana");
    assert_eq!(doc.pages.len(), 1);
    let _ = fs::remove_file(&src);
}

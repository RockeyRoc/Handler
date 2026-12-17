//! Rich document text extraction for Handler (`read_file` tool & workspace preview).
//!
//! Natively extracts clean UTF-8 text from:
//! - Office Open XML & OpenDocument: `.docx`, `.xlsx`, `.pptx`, `.odt`, `.ods`, `.odp`
//! - PDF documents: `.pdf` (`pdftotext` -> Python `pypdf`/`fitz`/`pdfplumber`/`pdfminer` -> pure-Rust literal fallback)
//! - Legacy `.doc` & `.rtf`
//! - UTF-16LE / UTF-16BE BOM & GB18030 Chinese plain text files

use std::fs;
use std::path::Path;
use std::process::Stdio;

use handler_core::HostExecContext;

/// Extracted document text along with a short human-readable parser label.
#[derive(Debug, Clone)]
pub struct ExtractedDocument {
    pub text: String,
    pub format_label: String,
}

/// Returns true if the file extension represents a rich binary/archive document format
/// that should be parsed rather than read as raw UTF-8 bytes.
pub fn is_rich_document_path(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    matches!(
        ext.as_str(),
        "pdf" | "docx" | "xlsx" | "pptx" | "odt" | "ods" | "odp" | "doc" | "rtf"
    )
}

/// Extracts readable UTF-8 text from rich documents (PDF, DOCX, XLSX, PPTX, ODT, DOC, RTF)
/// or BOM/GB18030-encoded text files. Returns `None` for normal UTF-8 plain text files so callers
/// can take the fast zero-overhead UTF-8 path.
pub fn try_extract_rich_document(path: &Path, wsl_distro: &str) -> Option<ExtractedDocument> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    match ext.as_str() {
        "docx" | "xlsx" | "pptx" | "odt" | "ods" | "odp" => {
            extract_zip_xml_office(path, &ext, wsl_distro)
        }
        "pdf" => extract_pdf(path, wsl_distro),
        "rtf" => extract_rtf(path),
        "doc" => extract_legacy_doc(path, wsl_distro),
        _ => extract_non_utf8_text_if_needed(path, wsl_distro),
    }
}

fn run_hidden_capture(program: &str, args: &[&str]) -> Option<String> {
    let mut cmd = std::process::Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    if text.trim().is_empty() {
        None
    } else {
        Some(text)
    }
}

fn map_path_for_wsl(path: &Path) -> String {
    let raw = path.to_string_lossy().to_string();
    // Handle \\wsl.localhost\<distro>\home\... or \\wsl$\<distro>\home\...
    let norm = raw.replace('\\', "/");
    for prefix in ["//wsl.localhost/", "//wsl$/"] {
        if let Some(rest) = norm.strip_prefix(prefix) {
            if let Some(idx) = rest.find('/') {
                return rest[idx..].to_string();
            }
        }
    }
    HostExecContext::map_host_path_to_linux(&raw)
}

fn run_python_script_on_path(script: &str, path: &Path, wsl_distro: &str) -> Option<String> {
    let host_path = path.to_string_lossy().to_string();
    // 1. Try native host Python first (fastest, handles Windows paths & \\wsl.localhost UNC paths directly)
    for (bin, prefix_args) in [
        ("python3", &[][..]),
        ("python", &[][..]),
        ("py", &["-3"][..]),
    ] {
        let mut args: Vec<&str> = Vec::with_capacity(prefix_args.len() + 3);
        args.extend_from_slice(prefix_args);
        args.push("-c");
        args.push(script);
        args.push(&host_path);
        if let Some(text) = run_hidden_capture(bin, &args) {
            return Some(text);
        }
    }

    // 2. Fallback to WSL Python (always present in Kali/Ubuntu WSL)
    if cfg!(windows) {
        let linux_path = map_path_for_wsl(path);
        let distro = wsl_distro.trim();
        let args: Vec<&str> = if distro.is_empty() {
            vec!["-e", "python3", "-c", script, &linux_path]
        } else {
            vec!["-d", distro, "-e", "python3", "-c", script, &linux_path]
        };
        if let Some(text) = run_hidden_capture("wsl.exe", &args) {
            return Some(text);
        }
    }
    None
}

fn extract_zip_xml_office(path: &Path, ext: &str, wsl_distro: &str) -> Option<ExtractedDocument> {
    // 100% Python stdlib (zipfile + xml.etree.ElementTree), zero pip dependencies!
    const OFFICE_PY: &str = r#"
import sys, zipfile, xml.etree.ElementTree as ET, re

p = sys.argv[1]
ext = p.rsplit('.', 1)[-1].lower()
sys.stdout.reconfigure(encoding='utf-8', errors='replace')

def local(tag):
    return tag.rsplit('}', 1)[-1] if '}' in tag else tag

out = []
with zipfile.ZipFile(p, 'r') as z:
    names = z.namelist()
    if ext == 'docx':
        targets = [n for n in ['word/document.xml'] if n in names]
        targets += sorted(n for n in names if re.match(r'^word/(header|footer)\d+\.xml$', n))
        for t in targets:
            root = ET.fromstring(z.read(t))
            for elem in root.iter():
                lt = local(elem.tag)
                if lt == 'p':
                    parts = [e.text for e in elem.iter() if local(e.tag) == 't' and e.text]
                    if parts:
                        out.append(''.join(parts))
                elif lt == 'tbl':
                    pass
    elif ext == 'xlsx':
        shared = []
        if 'xl/sharedStrings.xml' in names:
            sroot = ET.fromstring(z.read('xl/sharedStrings.xml'))
            for si in sroot.iter():
                if local(si.tag) == 'si':
                    shared.append(''.join(e.text for e in si.iter() if local(e.tag) == 't' and e.text))
        sheets = sorted(n for n in names if re.match(r'^xl/worksheets/sheet\d+\.xml$', n))
        for s in sheets:
            out.append(f'=== {s} ===')
            sroot = ET.fromstring(z.read(s))
            for row in sroot.iter():
                if local(row.tag) == 'row':
                    vals = []
                    for c in row:
                        if local(c.tag) != 'c':
                            continue
                        ctype = c.attrib.get('t', '')
                        v = next((ch.text for ch in c if local(ch.tag) == 'v' and ch.text), None)
                        if ctype == 's' and v is not None and v.isdigit() and int(v) < len(shared):
                            vals.append(shared[int(v)])
                        elif ctype == 'inlineStr':
                            vals.append(''.join(e.text for e in c.iter() if local(e.tag) == 't' and e.text))
                        elif v is not None:
                            vals.append(v)
                        else:
                            vals.append('')
                    line = '\t'.join(vals).strip()
                    if line:
                        out.append(line)
    elif ext == 'pptx':
        slides = sorted(
            (n for n in names if re.match(r'^ppt/slides/slide\d+\.xml$', n)),
            key=lambda x: int(re.search(r'(\d+)\.xml$', x).group(1)),
        )
        for idx, s in enumerate(slides, 1):
            out.append(f'--- Slide {idx} ---')
            sroot = ET.fromstring(z.read(s))
            for pnode in sroot.iter():
                if local(pnode.tag) == 'p':
                    parts = [e.text for e in pnode.iter() if local(e.tag) == 't' and e.text]
                    if parts:
                        out.append(''.join(parts))
    elif ext in ('odt', 'ods', 'odp'):
        if 'content.xml' in names:
            root = ET.fromstring(z.read('content.xml'))
            for elem in root.iter():
                if local(elem.tag) in ('p', 'h'):
                    txt = ''.join(elem.itertext()).strip()
                    if txt:
                        out.append(txt)

print('\n'.join(out))
"#;

    if let Some(text) = run_python_script_on_path(OFFICE_PY, path, wsl_distro) {
        return Some(ExtractedDocument {
            text,
            format_label: format!("{}-xml", ext),
        });
    }
    None
}

fn extract_pdf(path: &Path, wsl_distro: &str) -> Option<ExtractedDocument> {
    let host_path = path.to_string_lossy().to_string();

    // 1. Try native `pdftotext` on host
    if let Some(text) = run_hidden_capture("pdftotext", &["-enc", "UTF-8", "-layout", &host_path, "-"])
    {
        return Some(ExtractedDocument {
            text: handler_core::normalize_policy_text(&text),
            format_label: "pdf-pdftotext".to_string(),
        });
    }

    // 2. On Windows, try WSL `pdftotext` (poppler-utils is standard in Kali/Ubuntu WSL)
    if cfg!(windows) {
        let linux_path = map_path_for_wsl(path);
        let distro = wsl_distro.trim();
        let args: Vec<&str> = if distro.is_empty() {
            vec!["-e", "pdftotext", "-enc", "UTF-8", "-layout", &linux_path, "-"]
        } else {
            vec![
                "-d",
                distro,
                "-e",
                "pdftotext",
                "-enc",
                "UTF-8",
                "-layout",
                &linux_path,
                "-",
            ]
        };
        if let Some(text) = run_hidden_capture("wsl.exe", &args) {
            return Some(ExtractedDocument {
                text: handler_core::normalize_policy_text(&text),
                format_label: "pdf-wsl-pdftotext".to_string(),
            });
        }
    }

    // 3. Try Python PDF libraries (pypdf / PyPDF2 / fitz / pdfplumber / pdfminer) on host or WSL
    const PDF_PY: &str = r#"
import sys
p = sys.argv[1]
sys.stdout.reconfigure(encoding='utf-8', errors='replace')

def emit(pages):
    txt = '\n\n'.join(f'--- Page {i} ---\n{t}' for i, t in enumerate(pages, 1) if t and t.strip())
    if txt.strip():
        print(txt)
        sys.exit(0)

for mod in ('pypdf', 'PyPDF2'):
    try:
        m = __import__(mod)
        reader = m.PdfReader(p)
        emit([pg.extract_text() or '' for pg in reader.pages])
    except Exception:
        pass

try:
    import fitz
    doc = fitz.open(p)
    emit([pg.get_text('text') for pg in doc])
except Exception:
    pass

try:
    import pdfplumber
    with pdfplumber.open(p) as pdf:
        emit([pg.extract_text() or '' for pg in pdf.pages])
except Exception:
    pass

try:
    from pdfminer.high_level import extract_text
    t = extract_text(p)
    if t and t.strip():
        print(t)
        sys.exit(0)
except Exception:
    pass

sys.exit(1)
"#;

    if let Some(text) = run_python_script_on_path(PDF_PY, path, wsl_distro) {
        return Some(ExtractedDocument {
            text: handler_core::normalize_policy_text(&text),
            format_label: "pdf-python".to_string(),
        });
    }

    // 4. Pure-Rust fallback for simple uncompressed PDFs
    if let Ok(raw) = fs::read(path) {
        let fallback = extract_pdf_literal_fallback(&raw);
        if !fallback.trim().is_empty() {
            return Some(ExtractedDocument {
                text: fallback,
                format_label: "pdf-rust-fallback".to_string(),
            });
        }
        return Some(ExtractedDocument {
            text: format!(
                "[PDF 文件: {} bytes，未提取到纯文本（可能是扫描图片型 PDF 或缺少 pdftotext/pypdf，请在 WSL 中安装 poppler-utils 或 pypdf）]",
                raw.len()
            ),
            format_label: "pdf-unextracted".to_string(),
        });
    }

    None
}

fn extract_pdf_literal_fallback(raw: &[u8]) -> String {
    let mut out = Vec::new();
    let mut i = 0usize;
    let limit = raw.len().min(2 * 1024 * 1024);
    while i < limit {
        if raw[i] == b'(' {
            i += 1;
            let mut buf = Vec::new();
            let mut depth = 1usize;
            while i < limit && depth > 0 {
                let b = raw[i];
                if b == b'\\' && i + 1 < limit {
                    i += 1;
                    match raw[i] {
                        b'n' => buf.push(b'\n'),
                        b'r' => buf.push(b'\r'),
                        b't' => buf.push(b'\t'),
                        other => buf.push(other),
                    }
                } else if b == b'(' {
                    depth += 1;
                    buf.push(b);
                } else if b == b')' {
                    depth -= 1;
                    if depth > 0 {
                        buf.push(b);
                    }
                } else {
                    buf.push(b);
                }
                i += 1;
            }
            if buf.len() >= 3 && buf.iter().all(|&c| c >= 0x20 || matches!(c, b'\n' | b'\r' | b'\t'))
            {
                let s = String::from_utf8_lossy(&buf).trim().to_string();
                if s.len() >= 3 {
                    out.push(s);
                }
            }
        } else {
            i += 1;
        }
    }
    out.join("\n")
}

fn extract_legacy_doc(path: &Path, wsl_distro: &str) -> Option<ExtractedDocument> {
    let host_path = path.to_string_lossy().to_string();
    for bin in ["antiword", "catdoc"] {
        if let Some(text) = run_hidden_capture(bin, &[&host_path]) {
            return Some(ExtractedDocument {
                text,
                format_label: format!("doc-{bin}"),
            });
        }
    }
    if cfg!(windows) {
        let linux_path = map_path_for_wsl(path);
        let distro = wsl_distro.trim();
        for bin in ["antiword", "catdoc"] {
            let args: Vec<&str> = if distro.is_empty() {
                vec!["-e", bin, &linux_path]
            } else {
                vec!["-d", distro, "-e", bin, &linux_path]
            };
            if let Some(text) = run_hidden_capture("wsl.exe", &args) {
                return Some(ExtractedDocument {
                    text,
                    format_label: format!("doc-wsl-{bin}"),
                });
            }
        }
    }
    // Python UTF-16LE clean text fallback for OLE2 Word 97-2003 `.doc`
    const DOC_PY: &str = r#"
import sys, re
p = sys.argv[1]
sys.stdout.reconfigure(encoding='utf-8', errors='replace')
data = open(p, 'rb').read(4 * 1024 * 1024)
# Extract readable UTF-16LE CJK/ASCII runs
txt = data.decode('utf-16le', errors='ignore')
runs = re.findall(r'[\u4e00-\u9fffA-Za-z0-9\s.,;:!?()\[\]{}/\\\-_+=@#$%^&*《》【】（）“”，。：；？！、]{8,}', txt)
clean = '\n'.join(r.strip() for r in runs if len(r.strip()) >= 8)
if clean:
    print(clean)
"#;
    run_python_script_on_path(DOC_PY, path, wsl_distro).map(|text| ExtractedDocument {
        text,
        format_label: "doc-utf16-fallback".to_string(),
    })
}

fn extract_rtf(path: &Path) -> Option<ExtractedDocument> {
    let raw = fs::read_to_string(path).ok()?;
    let mut out = String::with_capacity(raw.len() / 2);
    let bytes = raw.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'{' | b'}' => i += 1,
            b'\\' => {
                i += 1;
                if i >= bytes.len() {
                    break;
                }
                if bytes[i] == b'\'' && i + 2 < bytes.len() {
                    if let Ok(hex) = u8::from_str_radix(&raw[i + 1..i + 3], 16) {
                        if (0x20..=0x7E).contains(&hex) {
                            out.push(hex as char);
                        }
                    }
                    i += 3;
                } else if bytes[i] == b'u' && i + 1 < bytes.len() && (bytes[i + 1].is_ascii_digit() || bytes[i + 1] == b'-') {
                    i += 1;
                    let start = i;
                    if bytes[i] == b'-' {
                        i += 1;
                    }
                    while i < bytes.len() && bytes[i].is_ascii_digit() {
                        i += 1;
                    }
                    if let Ok(code) = raw[start..i].parse::<i32>() {
                        let u = if code < 0 { (code + 65536) as u32 } else { code as u32 };
                        if let Some(ch) = char::from_u32(u) {
                            out.push(ch);
                        }
                    }
                    // skip replacement char after \uN
                    if i < bytes.len() && bytes[i] == b'?' {
                        i += 1;
                    }
                } else {
                    let start = i;
                    while i < bytes.len() && bytes[i].is_ascii_alphabetic() {
                        i += 1;
                    }
                    let word = &raw[start..i];
                    if matches!(word, "par" | "line") {
                        out.push('\n');
                    } else if word == "tab" {
                        out.push('\t');
                    }
                    while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'-') {
                        i += 1;
                    }
                    if i < bytes.len() && bytes[i] == b' ' {
                        i += 1;
                    }
                }
            }
            b'\r' | b'\n' => i += 1,
            c => {
                out.push(c as char);
                i += 1;
            }
        }
    }
    Some(ExtractedDocument {
        text: out,
        format_label: "rtf".to_string(),
    })
}

fn extract_non_utf8_text_if_needed(path: &Path, wsl_distro: &str) -> Option<ExtractedDocument> {
    let raw = fs::read(path).ok()?;
    if raw.len() >= 2 && raw[0] == 0xFF && raw[1] == 0xFE {
        // UTF-16LE BOM
        let units: Vec<u16> = raw[2..]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        return Some(ExtractedDocument {
            text: String::from_utf16_lossy(&units),
            format_label: "utf16le".to_string(),
        });
    }
    if raw.len() >= 2 && raw[0] == 0xFE && raw[1] == 0xFF {
        // UTF-16BE BOM
        let units: Vec<u16> = raw[2..]
            .chunks_exact(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        return Some(ExtractedDocument {
            text: String::from_utf16_lossy(&units),
            format_label: "utf16be".to_string(),
        });
    }
    // Check if it's a non-UTF-8 text file (e.g. Windows GBK / GB18030 Chinese .txt/.csv/.md)
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    let is_text_ext = matches!(
        ext.as_str(),
        "txt" | "md" | "csv" | "tsv" | "log" | "json" | "yaml" | "yml" | "xml" | "html" | "htm" | "sql" | "ini" | "conf"
    );
    if is_text_ext && std::str::from_utf8(&raw).is_err() {
        const GBK_PY: &str = r#"
import sys
sys.stdout.reconfigure(encoding='utf-8', errors='replace')
data = open(sys.argv[1], 'rb').read(2 * 1024 * 1024)
print(data.decode('gb18030', errors='replace'))
"#;
        if let Some(text) = run_python_script_on_path(GBK_PY, path, wsl_distro) {
            return Some(ExtractedDocument {
                text,
                format_label: "gb18030".to_string(),
            });
        }
    }
    None
}

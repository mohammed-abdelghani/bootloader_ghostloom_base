//! Host assembler for `glb-stub.bin` (docs/02-components.md) — invoked by
//! `cargo xtask build-stub`. Lives in gl-stub so the image layout has ONE
//! source of truth shared with the runtime reader, without adding an
//! `xtask → gl-stub` dependency edge (docs/04-development.md). Data layout only; no
//! firmware logic runs here.
//!
//! Modes:
//! - assemble: `--stub-raw <bin> --kernel-blob <bin> --target 0x48000000
//! --out glb-stub.bin [--lang ar|en --glyphs <txt> --strings <txt>
//! --png <path>]` — with `--lang` the window message is rendered from the
//!   glyph table and baked after the kernel blob; the config block
//!   carries msg_offset/len/width/height. Deterministic: same inputs →
//!   byte-identical image.
//! - render-only: `--render-only --glyphs <txt> --strings <txt> --lang ar
//! --out msg-ar.bin [--png msg-ar.png]` — used by `cargo xtask assets`.

use std::process::ExitCode;

use gl_hal::Keys;
use gl_stub::config::{Lang, StubConfig};

fn main() -> ExitCode {
    match run() {
        Ok(summary) => {
            print!("{summary}");
            ExitCode::SUCCESS
        }
        Err(msg) => {
            eprintln!("assemble-stub: {msg}");
            ExitCode::FAILURE
        }
    }
}

struct Args {
    stub_raw: Option<Vec<u8>>,
    kernel_blob: Option<Vec<u8>>,
    out: String,
    target: u64,
    opts: gl_stub::layout::AssembleOptions,
    lang: Option<String>,
    glyphs: String,
    strings: String,
    png: Option<String>,
    render_only: bool,
}

impl Default for Args {
    fn default() -> Self {
        Self {
            stub_raw: None,
            kernel_blob: None,
            out: String::new(),
            target: 0,
            opts: gl_stub::layout::AssembleOptions::default(),
            lang: None,
            glyphs: "assets/fonts/msg-glyphs.txt".to_string(),
            strings: "assets/strings/window-message.txt".to_string(),
            png: None,
            render_only: false,
        }
    }
}

fn run() -> Result<String, String> {
    let raw: Vec<String> = std::env::args().skip(1).collect();
    let mut a = Args::default();
    let mut i = 0;
    while i < raw.len() {
        let flag = raw[i].as_str();
        if flag == "--render-only" {
            a.render_only = true;
            i += 1;
            continue;
        }
        let value = match raw.get(i + 1) {
            Some(v) => v.as_str(),
            None => return Err(format!("missing value for '{flag}'")),
        };
        i += 2;
        match flag {
            "--stub-raw" => a.stub_raw = Some(read_file(value)?),
            "--kernel-blob" => a.kernel_blob = Some(read_file(value)?),
            "--out" => a.out = value.to_string(),
            "--target" => a.target = parse_u64(value)?,
            "--timeout-ms" => a.opts.timeout_ms = parse_u32(value)?,
            "--lang" => a.lang = Some(value.to_string()),
            "--glyphs" => a.glyphs = value.to_string(),
            "--strings" => a.strings = value.to_string(),
            "--png" => a.png = Some(value.to_string()),
            "--show-message" => a.opts.show_message = parse_bool(value)?,
            "--detect-held" => a.opts.detect_held = parse_bool(value)?,
            other => return Err(format!("unknown flag '{other}'")),
        }
    }

    let glyph_src = read_file(&a.glyphs)?;
    let table = gl_stub::message::GlyphTable::parse(&String::from_utf8_lossy(&glyph_src))
        .map_err(|e| format!("glyphs {}: {e:?}", a.glyphs))?;

    let msg_bitmap = match &a.lang {
        Some(lang) => {
            let strings = read_file(&a.strings)?;
            let text = extract_text(&String::from_utf8_lossy(&strings), lang)?;
            let bm = gl_stub::message::render(&text, &table)
                .map_err(|e| format!("render {lang}: {e:?}"))?;
            bm.check_budget()
                .map_err(|e| format!("budget {lang}: {e:?}"))?;
            if let Some(png) = &a.png {
                write_file(png, &bm.png())?;
            }
            Some((lang.clone(), bm))
        }
        None => None,
    };

    if a.render_only {
        let (lang_used, bm) = match msg_bitmap {
            Some(x) => x,
            None => return Err("--render-only needs --lang".to_string()),
        };
        let _ = lang_used;
        if a.out.is_empty() {
            return Err("--out is required".to_string());
        }
        write_file(&a.out, &bm.data)?;
        let out = &a.out;
        return Ok(format!(
            "assemble-stub: render-only OK — {out} ({} bytes, {}x{}, budget {MSG_BUDGET} B)\n",
            bm.data.len(),
            bm.width,
            bm.height
        ));
    }

    let stub_raw = a.stub_raw.ok_or("--stub-raw is required")?;
    let kernel_blob = a.kernel_blob.ok_or("--kernel-blob is required")?;
    if a.out.is_empty() {
        return Err("--out is required".to_string());
    }
    if a.target == 0 {
        return Err("--target is required".to_string());
    }

    let cfg = StubConfig {
        key: Keys::VOL_UP, // docs/02-components.md default; full key map lands with the UI font work
        timeout_ms: a.opts.timeout_ms,
        show_message: a.opts.show_message,
        language: match a.opts.language {
            1 => Lang::En,
            _ => Lang::Ar,
        },
        detect_held: a.opts.detect_held,
        // msg placement fields are patched by build_stub_image when baked
        msg_offset: 0,
        msg_len: 0,
        msg_width: 0,
        msg_height: 0,
    };

    let msg_bytes = msg_bitmap.as_ref().map(|(_, bm)| bm.data.clone());
    let image = gl_stub::layout::build_stub_image(
        &stub_raw,
        &kernel_blob,
        &cfg,
        a.target,
        msg_bytes.as_deref(),
    )
    .map_err(|e| format!("layout: {e:?}"))?;

    if let Some(dir) = std::path::Path::new(&a.out).parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    }
    write_file(&a.out, &image)?;

    let blob_off = (stub_raw.len() as u64).next_multiple_of(8);
    let kernel_off = blob_off + gl_stub::layout::CONFIG_SIZE;
    let lang = match cfg.language {
        Lang::Ar => "ar",
        Lang::En => "en",
    };
    let msg_note = match &msg_bitmap {
        Some((l, bm)) => format!(
            " msg[{l}]: {}x{}, {} bytes @0x{:X}",
            bm.width,
            bm.height,
            bm.data.len(),
            kernel_off + kernel_blob.len() as u64
        ),
        None => String::from(" msg: none"),
    };
    let out = &a.out;
    Ok(format!(
        "assemble-stub: OK — wrote {out} ({} bytes)\n  layout: target@0x{:02X} ksize@0x{:02X} config@0x{blob_off:X} kernel@0x{kernel_off:X}{msg_note}\n  target={:#x} kernel={} bytes config: timeout {}ms lang {lang} show_message {} detect_held {}\n  deterministic: same inputs produce identical bytes \n",
        image.len(),
        gl_stub::layout::TARGET_OFFSET,
        gl_stub::layout::KERNEL_SIZE_OFFSET,
        a.target,
        kernel_blob.len(),
        cfg.timeout_ms,
        cfg.show_message,
        cfg.detect_held,
    ))
}

fn extract_text(strings: &str, lang: &str) -> Result<String, String> {
    for line in strings.lines() {
        let line = line.trim_start();
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        let prefix = format!("{lang}:");
        if let Some(rest) = line.strip_prefix(&prefix) {
            return Ok(rest.trim().to_string());
        }
    }
    Err(format!("language '{lang}' not found in strings"))
}

const MSG_BUDGET: usize = gl_stub::message::MSG_BUDGET;

fn read_file(path: &str) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|e| format!("read {path}: {e}"))
}

fn write_file(path: &str, bytes: &[u8]) -> Result<(), String> {
    if let Some(dir) = std::path::Path::new(path).parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    }
    std::fs::write(path, bytes).map_err(|e| format!("write {path}: {e}"))
}

fn parse_u64(s: &str) -> Result<u64, String> {
    let t = s.trim();
    match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(hex) => u64::from_str_radix(hex, 16).map_err(|e| format!("parse '{s}': {e}")),
        None => t.parse::<u64>().map_err(|e| format!("parse '{s}': {e}")),
    }
}

fn parse_u32(s: &str) -> Result<u32, String> {
    s.parse::<u32>().map_err(|e| format!("parse '{s}': {e}"))
}

fn parse_bool(s: &str) -> Result<bool, String> {
    match s {
        "true" | "enabled" => Ok(true),
        "false" | "disabled" => Ok(false),
        other => Err(format!("parse bool '{other}' (true|false)")),
    }
}

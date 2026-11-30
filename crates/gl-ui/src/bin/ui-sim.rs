//! `ui-sim` — GLB UI host simulator (F-075 + F-083, docs/19 §8).
//! Renders the home screen in theme/direction combinations and writes PNG
//! screenshots; injects key/touch sequences to demonstrate interaction.
//! Device identity and dimensions usually arrive via `cargo xtask ui-sim`
//! from the board's `build.prop` (F-090, docs/21).
//!
//! USAGE: ui-sim --out <dir> [--width W --height H] [--lang ar|en|both]
//!                [--device NAME] [--manufacturer NAME]

use std::process::ExitCode;

use gl_ui::sim::SimSession;
use gl_ui::theme::Theme;

fn arg<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1))
        .map(String::as_str)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out_dir = arg(&args, "--out").unwrap_or("target/ui-sim");
    let width: u32 = arg(&args, "--width")
        .and_then(|v| v.parse().ok())
        .unwrap_or(720);
    let height: u32 = arg(&args, "--height")
        .and_then(|v| v.parse().ok())
        .unwrap_or(1600);
    let lang = arg(&args, "--lang").unwrap_or("both");
    let device = arg(&args, "--device").unwrap_or("SIM-DEVICE");
    let manufacturer = arg(&args, "--manufacturer").unwrap_or("sim");

    if std::fs::create_dir_all(out_dir).is_err() {
        eprintln!("ui-sim: cannot create {out_dir}");
        return ExitCode::FAILURE;
    }

    let themes = [("dark", Theme::DARK), ("light", Theme::LIGHT)];
    let langs: [(&str, bool); 2] = [("ar", true), ("en", false)];

    let mut files = 0;
    for (tname, theme) in themes {
        for (lname, rtl) in langs {
            if lang != "both" && lang != lname {
                continue;
            }
            let mut sim = SimSession::new(width, height, theme, rtl, lname, device, manufacturer);
            sim.render();
            // demonstrate interaction: move focus then select with a tap
            let _ = sim.key("vol_down");
            let area = sim.tiles_area();
            let _ = sim.mouse(area.x + 5, area.y + 5, true, false);
            let _ = sim.mouse(area.x + 5, area.y + 5, false, false);
            let path = format!("{out_dir}/home-{tname}-{lname}.png");
            match sim.screenshot(&path) {
                Ok(()) => {
                    println!("ui-sim: wrote {path} ({width}x{height}, device={device})");
                    files += 1;
                }
                Err(e) => {
                    eprintln!("ui-sim: write {path}: {e}");
                    return ExitCode::FAILURE;
                }
            }
        }
    }
    let (font_name, fw, fh) = gl_ui::font_info();
    println!("ui-sim: {files} screenshot(s) — font: {font_name} ({fw}x{fh})");
    ExitCode::SUCCESS
}

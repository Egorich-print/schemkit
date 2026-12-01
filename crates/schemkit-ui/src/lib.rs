//! SchemKit desktop UI: Tauri v2 shell around the schemkit-core solver.
//!
//! The Svelte front end calls `source_info` to render a circuit preview and
//! `analyze_source` to run DC / transient / AC analyses. Results come back as
//! JSON and are rendered as tables and interactive charts in the browser.

use schemkit_core::kicad::parse_kicad_sch;
use schemkit_core::measure::{
    DB_FLOOR_DB, MeasResult, SlopeWarning, band_level, eval_ac, eval_tran, parse_meas, psd,
    spectral_slope_checked,
};
use schemkit_core::netlist::{load_file, load_text, to_netlist};
use schemkit_core::project::{ComponentKind, Project, ProjectComponent};
use schemkit_core::results::NO_RESPONSE;
use schemkit_core::schematic::{Component, SourceWaveform};
use schemkit_core::solver::{solve_ac, solve_dc, solve_transient, solve_transient_uic};
use schemkit_core::{Cx, Schematic};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::time::Instant;

/// A loaded circuit source: either a geometry-carrying project or a bare netlist.
enum Loaded {
    Project(Project, String, Vec<String>),
    Netlist(Schematic, String, Vec<String>, Directives),
}

/// The analysis directives a deck spells out, kept so the panel can show them and
/// so an analysis can fall back to them.
///
/// The editor shows a user a whole deck, and `.tran 1u 20m` / `.ac dec 10 1 1k` /
/// `UIC` in it used to be discarded: `analyze_source` looked only at the four
/// numbers the panel holds and always started a transient from the DC operating
/// point, so half the text on screen had no effect on the number under it
/// (04-A14). Nothing is invented here — these are the values the deck asked for,
/// reported as `deck` in the result's `meta`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Directives {
    tran: Option<(f64, f64)>,
    uic: bool,
    ac: Option<(f64, f64, usize)>,
}

impl Directives {
    fn parse(text: &str) -> Result<Self, String> {
        let mut found = Directives::default();
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('*') || trimmed.starts_with(';') {
                continue;
            }
            let tokens: Vec<&str> = trimmed.split_whitespace().collect();
            match tokens.first().map(|t| t.to_ascii_lowercase()).as_deref() {
                Some(".tran") if tokens.len() >= 3 => {
                    let tstep = schemkit_core::unit::parse_value(tokens[1])
                        .map_err(|e| format!(".tran: {e}"))?;
                    let tstop = schemkit_core::unit::parse_value(tokens[2])
                        .map_err(|e| format!(".tran: {e}"))?;
                    if tstop > tstep && tstep > 0.0 {
                        found.tran = Some((tstep, tstop));
                    }
                    // `UIC` rides on the same line: the CLI reads it, so the panel
                    // has to be able to express it or the deck is half readable.
                    if tokens.iter().any(|t| t.eq_ignore_ascii_case("uic")) {
                        found.uic = true;
                    }
                }
                Some(".ac") => {
                    // Both spellings, as in the CLI: `.ac f0 f1 n` and
                    // `.ac dec|oct|lin n f0 f1`.
                    let rest = match tokens.get(1).map(|t| t.to_ascii_lowercase()) {
                        Some(kind) if matches!(kind.as_str(), "dec" | "oct" | "lin") => {
                            &tokens[2..]
                        }
                        _ => &tokens[1..],
                    };
                    if rest.len() >= 3
                        && let (Ok(f0), Ok(f1), Ok(n)) = (
                            schemkit_core::unit::parse_value(rest[0]),
                            schemkit_core::unit::parse_value(rest[1]),
                            rest[2].parse::<usize>(),
                        )
                        && f0 > 0.0
                        && f1 > f0
                        && n > 1
                    {
                        found.ac = Some((f0, f1, n));
                    }
                }
                _ => {}
            }
        }
        Ok(found)
    }

    fn to_json(self) -> Value {
        match (self.tran, self.ac) {
            (None, None) if !self.uic => json!({}),
            (tran, ac) => json!({
                "tran": tran.map(|(tstep, tstop)| json!({"tstep": tstep, "tstop": tstop})),
                "ac": ac.map(|(f0, f1, points)| json!({"f0": f0, "f1": f1, "points": points})),
                "uic": self.uic,
            }),
        }
    }
}

/// `load_source`'s two inputs: exactly one of them.
///
/// `text` used to win silently, so a command that passed both got an answer about
/// a document the caller did not name — the contract allowed it and the front end
/// never does it (04-B11). One input, or an error that names both.
fn load_source(path: Option<&str>, text: Option<&str>) -> Result<Loaded, String> {
    match (path, text) {
        (Some(_), Some(_)) => Err(
            "pass either path or text, not both: a file and an inline netlist are two \
             different circuits, and picking one silently would answer about a document \
             nobody asked for"
                .to_string(),
        ),
        (None, None) => Err("no path or text supplied".to_string()),
        (None, Some(t)) => {
            let loaded = load_text(t, None, &[]).map_err(|e| format!("netlist: {e}"))?;
            Ok(Loaded::Netlist(
                loaded.schematic,
                "Untitled netlist".to_string(),
                loaded.diagnostics,
                Directives::parse(&loaded.text)?,
            ))
        }
        (Some(p), None) => load_path(p),
    }
}

fn load_path(p: &str) -> Result<Loaded, String> {
    {
        let path = Path::new(p);
        let title = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(p)
            .to_string();
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        match ext.as_str() {
            "kicad_sch" | "sch" => {
                let raw = fs::read_to_string(path).map_err(|e| format!("read {p}: {e}"))?;
                let project = parse_kicad_sch(&raw)?;
                let diagnostics = project.import_diagnostics.clone();
                Ok(Loaded::Project(project, title, diagnostics))
            }
            "skproj" => {
                let raw = fs::read_to_string(path).map_err(|e| format!("read {p}: {e}"))?;
                let project: Project = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
                let diagnostics = project.import_diagnostics.clone();
                Ok(Loaded::Project(project, title, diagnostics))
            }
            _ => {
                let loaded = load_file(path, &[]).map_err(|e| format!("{p}: {e}"))?;
                Ok(Loaded::Netlist(
                    loaded.schematic,
                    title,
                    loaded.diagnostics,
                    Directives::parse(&loaded.text)?,
                ))
            }
        }
    }
}

/// The `.meas` results and the PSD slope of one run, as the front end takes them.
///
/// The whole of `measure.rs` used to be reachable from the CLI only: the Tauri
/// app had no command for it, no field in the result and no plot, so a deck with a
/// `.meas` line in the editor showed a waveform and never showed what the line
/// asked for (04-B4). The document shape is the one `--meas-json` writes, so the
/// two exports cannot drift: `name/value/unit/ok/error` per row, `failed` counted,
/// and the PSD block with the machine-readable `character`.
///
/// `deck_text` is the source as the user typed it, because that is where `.meas`
/// lives; a project or a sheet has none, and this says so rather than inventing a
/// measurement.
fn measurements_block(
    deck_text: Option<&str>,
    names: &[String],
    tran: Option<(&[f64], &[Vec<f64>])>,
    ac: Option<(&[f64], &[Vec<Cx>])>,
) -> Result<Value, String> {
    let Some(text) = deck_text else {
        return Ok(json!({ "measurements": [], "failed": 0, "db_floor_db": DB_FLOOR_DB }));
    };
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let specs = match parse_meas(text, &names) {
        Ok(specs) => specs,
        Err(e) => return Err(format!("measurement parse: {e}")),
    };
    let mut results: Vec<MeasResult> = Vec::new();
    if let Some((t, rows)) = tran {
        results.extend(eval_tran(&specs, t, rows));
    }
    if let Some((freqs, rows)) = ac {
        results.extend(eval_ac(&specs, freqs, rows));
    }
    let rows: Vec<Value> = results
        .iter()
        .map(|r| {
            json!({
                "name": r.name,
                // `NO_RESPONSE` and not `0.0`: a measurement nobody took is not a
                // measured zero, and `null` in a table of numbers reads as a value.
                "value": if r.ok && r.value.is_finite() { json!(r.value) } else { json!(NO_RESPONSE) },
                "unit": r.unit,
                "ok": r.ok,
                "error": r.error,
            })
        })
        .collect();
    Ok(json!({
        "measurements": rows,
        "failed": results.iter().filter(|r| !r.ok).count(),
        "db_floor_db": DB_FLOOR_DB,
    }))
}

/// The PSD of one transient trace: the fit band, the slope and the verdict core
/// gave it, as the front end takes them. `None` when the node is not in the trace.
fn psd_block(t: &[f64], y: &[f64]) -> Option<Value> {
    let spectrum = psd(t, y);
    if spectrum.freqs.is_empty()
        || !spectrum.df.is_finite()
        || spectrum.freqs.iter().any(|v| !v.is_finite())
        || spectrum.psd.iter().any(|v| !v.is_finite())
    {
        return None;
    }
    let first = spectrum.freqs.first().copied().unwrap_or(0.0);
    let last = spectrum.freqs.last().copied().unwrap_or(0.0);
    let (f1, f2) = if last / 10.0 > first * 10.0 {
        (first * 10.0, last / 10.0)
    } else {
        (first.max(spectrum.df), last)
    };
    let fit = spectral_slope_checked(&spectrum, f1, f2, 10);
    let (mean, below_peak) = band_level(&spectrum, f1, f2);
    if !fit.slope.is_finite() || !fit.r2.is_finite() || !mean.is_finite() || !below_peak.is_finite()
    {
        return None;
    }
    Some(json!({
        "bins": spectrum.freqs.len(),
        "df": spectrum.df,
        "band": [f1, f2],
        "mean_psd": mean,
        "band_below_peak_db": below_peak,
        "slope_db_per_decade": fit.slope,
        "r2": fit.r2,
        "fit_bins": fit.bins,
        "character": match fit.warning {
            SlopeWarning::NarrowBand => "band-too-narrow",
            SlopeWarning::ToneLike => "tone-in-band",
            SlopeWarning::PoorFit => "poor-fit",
            SlopeWarning::None if below_peak < -80.0 => "no-signal-in-band",
            SlopeWarning::None => "noise-slope",
        },
        "warning": match fit.warning {
            SlopeWarning::None => "none",
            SlopeWarning::NarrowBand => "narrow-band",
            SlopeWarning::PoorFit => "poor-fit",
            SlopeWarning::ToneLike => "tone-in-band",
        },
        "in_band_peak_db_above_mean": fit.in_band_peak.map(|(_, db)| db),
    }))
}

/// Compile a source down to a simulation [`Schematic`], applying per-component
/// value overrides (e.g. an interactively tuned potentiometer) by component id.
fn load_schematic(
    path: Option<&str>,
    text: Option<&str>,
    overrides: &HashMap<String, f64>,
    wipers: &HashMap<String, f64>,
    switches: &HashMap<String, bool>,
) -> Result<(Schematic, String), String> {
    match load_source(path, text)? {
        Loaded::Project(mut p, t, _) => {
            for c in &mut p.components {
                if let Some(v) = overrides.get(&c.id) {
                    c.value = *v;
                }
                if let Some(w) = wipers.get(&c.id) {
                    c.wiper = *w;
                }
                if let Some(s) = switches.get(&c.id) {
                    c.closed = *s;
                }
            }
            Ok((p.compile()?, t))
        }
        Loaded::Netlist(s, t, _, _) => Ok((s, t)),
    }
}

/// Apply the front end's interactive overrides to a loaded project.
fn apply_overrides(
    project: &mut Project,
    overrides: &HashMap<String, f64>,
    wipers: &HashMap<String, f64>,
    switches: &HashMap<String, bool>,
) {
    for c in &mut project.components {
        if let Some(v) = overrides.get(&c.id) {
            c.value = *v;
        }
        if let Some(w) = wipers.get(&c.id) {
            c.wiper = *w;
        }
        if let Some(s) = switches.get(&c.id) {
            c.closed = *s;
        }
    }
}

/// The analyses a source spells out in the document itself: a deck's `.tran` /
/// `.ac` / `UIC`, or a `.skproj`'s `tran` / `ac` fields.
fn directives_of(loaded: &Loaded) -> Directives {
    match loaded {
        Loaded::Project(p, _, _) => Directives {
            tran: p.tran.as_ref().map(|t| (t.tstep, t.tstop)),
            ac: p.ac.as_ref().map(|a| (a.f0, a.f1, a.points)),
            uic: false,
        },
        Loaded::Netlist(_, _, _, d) => *d,
    }
}

fn net_names(sch: &Schematic) -> Vec<String> {
    sch.nets.iter().map(|n| n.name.clone()).collect()
}

/// Format a float with a compact engineering suffix, e.g. `1000 -> "1 k"`.
fn fmt_eng(v: f64, unit: &str) -> String {
    if v == 0.0 {
        return format!("0 {unit}");
    }
    let a = v.abs();
    let (scaled, prefix) = if a >= 1e9 {
        (v / 1e9, "G")
    } else if a >= 1e6 {
        (v / 1e6, "M")
    } else if a >= 1e3 {
        (v / 1e3, "k")
    } else if a >= 1.0 {
        (v, "")
    } else if a >= 1e-3 {
        (v * 1e3, "m")
    } else if a >= 1e-6 {
        (v * 1e6, "µ")
    } else if a >= 1e-9 {
        (v * 1e9, "n")
    } else if a >= 1e-12 {
        (v * 1e12, "p")
    } else {
        (v, "")
    };
    let num = if prefix.is_empty() && a < 1e-12 {
        format!("{v:.2e}")
    } else {
        let s = format!("{scaled:.3}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    };
    format!("{num} {prefix}{unit}")
}

fn kind_key(c: &Component) -> &'static str {
    match c {
        Component::Resistor { .. } => "resistor",
        Component::Capacitor { .. } => "capacitor",
        Component::Inductor { .. } => "inductor",
        Component::VoltageSource { .. } => "vsource",
        Component::CurrentSource { .. } => "isource",
        Component::Diode { .. } => "diode",
        Component::Vcvs { .. } => "vcvs",
        Component::Vccs { .. } => "vccs",
        Component::Cccs { .. } => "cccs",
        Component::Ccvs { .. } => "ccvs",
        Component::Mosfet { .. } => "mosfet",
        Component::Bjt { .. } => "bjt",
        Component::Behavioral { .. } => "bsource",
    }
}

fn wave_note(wave: &schemkit_core::SourceWaveform) -> Option<String> {
    use schemkit_core::SourceWaveform as W;
    match wave {
        W::Dc => None,
        W::Pulse { v1, v2, period, .. } => Some(format!(
            "pulse {}→{} V, T={}",
            v1,
            v2,
            fmt_eng(*period, "s")
        )),
        W::Sine { va, freq, .. } => Some(format!(
            "sine {} @ {}",
            fmt_eng(*va, "V"),
            fmt_eng(*freq, "Hz")
        )),
        W::Pwl { points } => Some(format!("PWL, {} points", points.len())),
        W::Exp {
            v1, v2, tau1, tau2, ..
        } => Some(format!(
            "exp {}→{}, tau {}/{}",
            fmt_eng(*v1, "V"),
            fmt_eng(*v2, "V"),
            fmt_eng(*tau1, "s"),
            fmt_eng(*tau2, "s")
        )),
        W::Sffm { va, fc, fs, .. } => Some(format!(
            "sffm {} @ {}, mod {}",
            fmt_eng(*va, "V"),
            fmt_eng(*fc, "Hz"),
            fmt_eng(*fs, "Hz")
        )),
    }
}

/// A human-readable value string for the preview graph.
fn value_text(c: &Component) -> String {
    let out = match c {
        Component::Resistor { ohms, .. } => fmt_eng(*ohms, "Ω"),
        Component::Capacitor { farads, .. } => fmt_eng(*farads, "F"),
        Component::Inductor { henries, .. } => fmt_eng(*henries, "H"),
        Component::VoltageSource { dc, wave, .. } => match wave_note(wave) {
            Some(n) => format!("{} ({n})", fmt_eng(*dc, "V")),
            None => fmt_eng(*dc, "V"),
        },
        Component::CurrentSource { dc, wave, .. } => match wave_note(wave) {
            Some(n) => format!("{} ({n})", fmt_eng(*dc, "A")),
            None => fmt_eng(*dc, "A"),
        },
        Component::Diode { .. } => "diode".to_string(),
        Component::Bjt { npn, .. } => {
            if *npn {
                "NPN".to_string()
            } else {
                "PNP".to_string()
            }
        }
        Component::Behavioral {
            is_voltage, src, ..
        } => {
            format!("{} = {}", if *is_voltage { "V" } else { "I" }, src)
        }
        Component::Vcvs { gain, .. } => format!("gain {}", fmt_eng(*gain, "")).trim().to_string(),
        Component::Vccs { gain, .. } => format!("g {}", fmt_eng(*gain, "S")),
        Component::Cccs { gain, sense, .. } => format!("{} ×{}", sense, fmt_eng(*gain, "")),
        Component::Ccvs { gain, sense, .. } => format!("{} ×{}", sense, fmt_eng(*gain, "Ω")),
        Component::Mosfet { vth, kp, .. } => {
            format!("Vth {}  Kp {:.1e}", fmt_eng(*vth, "V"), kp)
        }
    };
    out.trim().to_string()
}

fn project_kind_key(k: ComponentKind) -> &'static str {
    k.as_str()
}

fn project_value_text(c: &ProjectComponent) -> String {
    let src = |unit: &str| match &c.wave {
        Some(w) => match wave_note(w) {
            Some(n) => format!("{} ({n})", fmt_eng(c.value, unit)),
            None => fmt_eng(c.value, unit),
        },
        None => fmt_eng(c.value, unit),
    };
    let out = match c.kind {
        ComponentKind::Resistor | ComponentKind::Potentiometer => fmt_eng(c.value, "Ω"),
        ComponentKind::Capacitor => fmt_eng(c.value, "F"),
        ComponentKind::Inductor => fmt_eng(c.value, "H"),
        ComponentKind::VoltageSource => src("V"),
        ComponentKind::CurrentSource => src("A"),
        ComponentKind::Diode => "diode".to_string(),
        ComponentKind::Ground => String::new(),
        ComponentKind::Power => c.nets.first().cloned().unwrap_or_default(),
        ComponentKind::Cccs => format!("×{}", fmt_eng(c.value, "S")),
        ComponentKind::Ccvs => format!("×{}", fmt_eng(c.value, "Ω")),
        ComponentKind::Mosfet => format!(
            "Vth {}  Kp {:.1e}",
            fmt_eng(c.params.get("VTH").copied().unwrap_or(0.7), "V"),
            c.params.get("KP").copied().unwrap_or(2e-5)
        ),
        ComponentKind::Led => "LED".to_string(),
        ComponentKind::OpAmp => "op-amp".to_string(),
        ComponentKind::Ud1208 => format!(
            "К140УД12 (ISET {} µA, f1 {} kHz)",
            c.params.get("ISET").copied().unwrap_or(15e-6) * 1e6,
            c.params.get("F1").copied().unwrap_or(1e5) / 1e3
        ),
        ComponentKind::Connector => "conn".to_string(),
        ComponentKind::Bjt => {
            if c.params.get("NPN").copied().unwrap_or(1.0) != 0.0 {
                "NPN".to_string()
            } else {
                "PNP".to_string()
            }
        }
        ComponentKind::Switch => {
            if c.closed {
                "closed".into()
            } else {
                "open".into()
            }
        }
    };
    out.trim().to_string()
}

/// Nets carried by exactly one pin that sits under a `no_connect` cross.
fn dead_nets(p: &Project) -> std::collections::HashSet<String> {
    let mut count: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
    for c in &p.components {
        for n in &c.nets {
            if !n.is_empty() {
                *count.entry(n.as_str()).or_default() += 1;
            }
        }
    }
    let mut dead = std::collections::HashSet::new();
    for c in &p.components {
        for (i, pt) in c.pin_pts.iter().enumerate() {
            let Some(n) = c.nets.get(i) else { continue };
            let marked = p
                .no_connects
                .iter()
                .any(|nc| (nc[0] - pt[0]).abs() < 0.05 && (nc[1] - pt[1]).abs() < 0.05);
            if marked && count.get(n.as_str()).copied().unwrap_or(0) <= 1 {
                dead.insert(n.clone());
            }
        }
    }
    dead
}

/// Build the graph for a project: carries real geometry (pin coordinates and
/// wire segments) so the schematic is drawn with its original layout.
fn project_graph(p: &Project, title: &str) -> Value {
    // Nets that exist only because a single pin sits under a KiCAD `no_connect`
    // cross carry no signal: hide them from node pickers and the DC table.
    let dead = dead_nets(p);
    let mut nets: Vec<String> = vec!["0".to_string()];
    for c in &p.components {
        for n in &c.nets {
            if !n.is_empty() && !dead.contains(n) && !nets.iter().any(|x| x == n) {
                nets.push(n.clone());
            }
        }
    }
    let comps: Vec<Value> = p
        .components
        .iter()
        .map(|c| {
            let control = if matches!(c.kind, ComponentKind::Cccs | ComponentKind::Ccvs)
                && !c.sense.is_empty()
            {
                json!([c.sense])
            } else {
                json!([])
            };
            json!({
                "kind": project_kind_key(c.kind),
                "name": c.id,
                "pins": c.nets,
                "pin_pts": c.pin_pts,
                "pin_labels": c.pin_labels,
                "control": control,
                "value": project_value_text(c),
                "value_num": c.value,
                "shapes": c.shapes,
                "wiper": c.wiper,
                "closed": c.closed,
                "editable": c.kind == ComponentKind::Potentiometer,
                "toggle": c.kind == ComponentKind::Switch,
                "synthetic": c.synthetic,
            })
        })
        .collect();
    json!({
        "title": title,
        "nets": nets,
        "components": comps,
        "geometry": true,
        "sketch": p.sketch,
        "sketch_nets": p.sketch_nets,
        "labels": p.labels,
        "no_connects": p.no_connects,
    })
}

fn component_terminals(c: &Component) -> (Vec<usize>, Vec<String>) {
    match c {
        Component::Resistor { n1, n2, .. }
        | Component::Capacitor { n1, n2, .. }
        | Component::Inductor { n1, n2, .. }
        | Component::VoltageSource { n1, n2, .. }
        | Component::CurrentSource { n1, n2, .. }
        | Component::Diode { n1, n2, .. }
        | Component::Cccs { n1, n2, .. }
        | Component::Ccvs { n1, n2, .. } => (vec![*n1, *n2], vec!["1".into(), "2".into()]),
        Component::Vcvs { n1, n2, c1, c2, .. } | Component::Vccs { n1, n2, c1, c2, .. } => (
            vec![*n1, *n2, *c1, *c2],
            vec!["1".into(), "2".into(), "c+".into(), "c-".into()],
        ),
        Component::Bjt { nc, nb, ne, .. } => (
            vec![*nc, *nb, *ne],
            vec!["C".into(), "B".into(), "E".into()],
        ),
        Component::Behavioral { n1, n2, .. } => (vec![*n1, *n2], vec!["1".into(), "2".into()]),
        Component::Mosfet { n1, n2, n3, n4, .. } => {
            let mut indices = vec![*n1, *n2, *n3];
            let mut labels = vec!["D".into(), "G".into(), "S".into()];
            if let Some(n) = n4 {
                indices.push(*n);
                labels.push("B".into());
            }
            (indices, labels)
        }
    }
}

fn component_value(c: &Component) -> f64 {
    match c {
        Component::Resistor { ohms, .. } => *ohms,
        Component::Capacitor { farads, .. } => *farads,
        Component::Inductor { henries, .. } => *henries,
        Component::VoltageSource { dc, .. } | Component::CurrentSource { dc, .. } => *dc,
        Component::Vcvs { gain, .. }
        | Component::Vccs { gain, .. }
        | Component::Cccs { gain, .. }
        | Component::Ccvs { gain, .. } => *gain,
        _ => 0.0,
    }
}

/// Build the structured graph the front end renders.
fn schematic_graph(sch: &Schematic, title: &str) -> Value {
    let nets = net_names(sch);
    let comps: Vec<Value> = sch
        .components
        .iter()
        .map(|c| {
            let n = |i: usize| nets.get(i).cloned().unwrap_or_default();
            let (indices, pin_labels) = component_terminals(c);
            let pins: Vec<String> = indices.iter().map(|i| n(*i)).collect();
            let control = match c {
                Component::Vcvs { c1, c2, .. } | Component::Vccs { c1, c2, .. } => {
                    vec![n(*c1), n(*c2)]
                }
                _ => Vec::new(),
            };
            json!({
                "kind": kind_key(c),
                "name": c.name(),
                "pins": pins,
                "pin_labels": pin_labels,
                "pin_pts": [],
                "control": control,
                "value": value_text(c),
                "value_num": component_value(c),
                "shapes": [],
                "wiper": 0.5,
                "closed": false,
                "editable": false,
                "toggle": false,
                "synthetic": false,
            })
        })
        .collect();
    json!({
        "title": title,
        "nets": nets,
        "components": comps,
        "geometry": false,
        "sketch": [],
        "sketch_nets": [],
        "labels": [],
        "no_connects": [],
    })
}

const MAX_AC_POINTS: usize = 2000;
const MAX_TRAN_STEPS: usize = 2_000_000;

/// A parameter the panel did not supply, so the run takes the deck's own value.
const FROM_DECK: &str = "deck";

#[allow(clippy::too_many_arguments)]
fn analyze_schematic(
    sch: &Schematic,
    kind: &str,
    dt: Option<f64>,
    tstop: Option<f64>,
    fstart: Option<f64>,
    fstop: Option<f64>,
    points: Option<usize>,
    ac_in: Option<&str>,
    directives: Directives,
    uic: Option<bool>,
    deck_text: Option<&str>,
    psd_node: Option<&str>,
) -> Result<Value, String> {
    let started = Instant::now();
    let names = net_names(sch);
    let ncomps = sch.components.len();
    let nnets = sch.nets.len();
    let mut meta_extra = serde_json::Map::new();
    let meta = |ms: f64, extra: &mut serde_json::Map<String, Value>| {
        let mut m = json!({ "components": ncomps, "nets": nnets, "elapsed_ms": ms });
        for (key, value) in extra.iter() {
            m[key] = value.clone();
        }
        m
    };
    match kind {
        "dc" => {
            let result = solve_dc(sch).map_err(|e| e.to_string())?;
            if result
                .node_voltages
                .iter()
                .chain(result.source_currents.iter())
                .any(|v| !v.is_finite())
            {
                return Err("DC solve returned non-finite data".to_string());
            }
            let map: Map<String, Value> = names
                .clone()
                .into_iter()
                .zip(result.node_voltages)
                .map(|(n, v)| (n, json!(v)))
                .collect();
            // The same shape for every kind of run: a caller reads `measurements`
            // without checking which analysis produced it (04-B4).
            let mut out = json!({
                "kind": "dc",
                "node_voltages": Value::Object(map),
                "meta": meta(started.elapsed().as_secs_f64() * 1e3, &mut meta_extra),
            });
            let block = measurements_block(deck_text, &names, None, None)?;
            out["measurements"] = block["measurements"].clone();
            out["failed"] = block["failed"].clone();
            out["db_floor_db"] = block["db_floor_db"].clone();
            out["psd"] = json!(null);
            Ok(out)
        }
        "tran" => {
            // 04-A13/A14: a field the user emptied arrives as `None`, and the value
            // that is actually used has to be *named* — both so the panel can block
            // a run on an empty field, and so the result can say where its numbers
            // came from. Nothing is guessed: a missing panel value falls back to
            // the deck's `.tran`, and to the documented default only when the deck
            // has none either.
            let (panel_dt, panel_tstop) = (dt, tstop);
            let (dt, dt_from) = match (dt, directives.tran.map(|t| t.0)) {
                (Some(v), _) => (v, "panel"),
                (None, Some(v)) => (v, FROM_DECK),
                (None, None) => (1e-5, "default"),
            };
            let (tstop, tstop_from) = match (tstop, directives.tran.map(|t| t.1)) {
                (Some(v), _) => (v, "panel"),
                (None, Some(v)) => (v, FROM_DECK),
                (None, None) => (0.01, "default"),
            };
            let uic = uic.unwrap_or(directives.uic);
            meta_extra.insert(
                "used".to_string(),
                json!({
                    "dt": dt,
                    "dt_from": dt_from,
                    "tstop": tstop,
                    "tstop_from": tstop_from,
                    "uic": uic,
                    "uic_from": if uic == directives.uic { FROM_DECK } else { "panel" },
                }),
            );
            if !dt.is_finite() || !tstop.is_finite() || dt <= 0.0 || tstop <= dt {
                return Err(format!(
                    "transient needs finite 0 < dt < tstop (dt={dt}, tstop={tstop})"
                ));
            }
            let steps = (tstop / dt).ceil();
            if !steps.is_finite() || steps > MAX_TRAN_STEPS as f64 {
                return Err(format!("transient exceeds the {MAX_TRAN_STEPS}-step limit"));
            }
            // `panel_dt`/`panel_tstop` exist to be asserted on in the tests: the
            // point of the fallback is that the panel values are *optional*, not
            // ignored.
            debug_assert!(panel_dt.is_none() || panel_dt == Some(dt));
            debug_assert!(panel_tstop.is_none() || panel_tstop == Some(tstop));
            let result = if uic {
                solve_transient_uic(sch, dt, tstop)
            } else {
                solve_transient(sch, dt, tstop)
            }
            .map_err(|e| e.to_string())?;
            if result.t.iter().any(|v| !v.is_finite())
                || result
                    .node_voltages
                    .iter()
                    .flatten()
                    .any(|v| !v.is_finite())
            {
                return Err("transient returned non-finite data".to_string());
            }
            let series: Vec<Value> = names
                .iter()
                .enumerate()
                .map(|(i, name)| {
                    let values: Vec<f64> = result.node_voltages.iter().map(|row| row[i]).collect();
                    json!({ "name": name, "values": values })
                })
                .collect();
            let mut out = json!({
                "kind": "tran",
                "t": result.t,
                "series": series,
                "meta": meta(started.elapsed().as_secs_f64() * 1e3, &mut meta_extra),
            });
            let block = measurements_block(
                deck_text,
                &names,
                Some((&result.t, &result.node_voltages)),
                None,
            )?;
            out["measurements"] = block["measurements"].clone();
            out["failed"] = block["failed"].clone();
            out["db_floor_db"] = block["db_floor_db"].clone();
            out["psd"] = match psd_node.and_then(|node| {
                names.iter().position(|n| n == node).map(|i| {
                    let y: Vec<f64> = result.node_voltages.iter().map(|row| row[i]).collect();
                    psd_block(&result.t, &y)
                })
            }) {
                Some(row) => row.unwrap_or(Value::Null),
                None => json!(null),
            };
            // Asked for and not produced is a refusal, not an empty row: the panel
            // would otherwise show a PSD section with nothing in it.
            if let Some(node) = psd_node
                && out["psd"].is_null()
            {
                return Err(format!(
                    "no spectral row for '{node}': the net is not in this transient, \
                     or the record is too short or non-finite to transform"
                ));
            }
            Ok(out)
        }
        "ac" => {
            let (fstart, fstart_from) = match (fstart, directives.ac.map(|a| a.0)) {
                (Some(v), _) => (v, "panel"),
                (None, Some(v)) => (v, FROM_DECK),
                (None, None) => (1.0, "default"),
            };
            let (fstop, fstop_from) = match (fstop, directives.ac.map(|a| a.1)) {
                (Some(v), _) => (v, "panel"),
                (None, Some(v)) => (v, FROM_DECK),
                (None, None) => (1e6, "default"),
            };
            let (points, points_from) = match (points, directives.ac.map(|a| a.2)) {
                (Some(v), _) => (v, "panel"),
                (None, Some(v)) => (v, FROM_DECK),
                (None, None) => (120, "default"),
            };
            meta_extra.insert(
                "used".to_string(),
                json!({
                    "fstart": fstart,
                    "fstart_from": fstart_from,
                    "fstop": fstop,
                    "fstop_from": fstop_from,
                    "points": points,
                    "points_from": points_from,
                }),
            );
            if !fstart.is_finite()
                || !fstop.is_finite()
                || fstart <= 0.0
                || fstop <= fstart
                || !(2..=MAX_AC_POINTS).contains(&points)
            {
                return Err(format!(
                    "AC needs finite 0 < fstart < fstop and 2..={MAX_AC_POINTS} points (fstart={fstart}, fstop={fstop}, points={points})"
                ));
            }
            let work = match ac_in {
                Some(net) if !net.is_empty() => {
                    let ni = sch
                        .nets
                        .iter()
                        .position(|n| n.name == net)
                        .ok_or_else(|| format!("AC input net '{net}' does not exist"))?;
                    // A current source from ground into ground stamps nothing,
                    // so the sweep would come back all zeros and look like a
                    // measurement. Say so instead.
                    if ni == 0 {
                        return Err(format!(
                            "AC input net '{net}' is ground; pick a signal net to inject into"
                        ));
                    }
                    let mut w = sch.clone();
                    w.add(Component::CurrentSource {
                        name: "ACIN".into(),
                        n1: ni,
                        n2: 0,
                        dc: 0.0,
                        ac_mag: 1.0,
                        ac_phase: 0.0,
                        wave: SourceWaveform::Dc,
                    });
                    w
                }
                _ => sch.clone(),
            };
            let work = &work;
            let dc = solve_dc(work).map_err(|e| e.to_string())?;
            if dc.node_voltages.iter().any(|v| !v.is_finite()) {
                return Err("AC DC operating point returned non-finite data".to_string());
            }
            let mut freqs: Vec<f64> = Vec::with_capacity(points);
            let mut ac_rows: Vec<Vec<Cx>> = Vec::with_capacity(points);
            let mut mag: Vec<Vec<f64>> = (0..names.len())
                .map(|_| Vec::with_capacity(points))
                .collect();
            let mut phase: Vec<Vec<f64>> = (0..names.len())
                .map(|_| Vec::with_capacity(points))
                .collect();
            let ratio = (fstop / fstart).ln() / (points as f64 - 1.0);
            for k in 0..points {
                let f = fstart * (k as f64 * ratio).exp();
                let result = solve_ac(work, f, &dc).map_err(|e| e.to_string())?;
                if result
                    .node_voltages
                    .iter()
                    .any(|v| !v.re.is_finite() || !v.im.is_finite() || !v.mag().is_finite())
                {
                    return Err(format!("AC returned non-finite data at {} Hz", f));
                }
                freqs.push(f);
                ac_rows.push(result.node_voltages.clone());
                for (i, c) in result.node_voltages.iter().enumerate() {
                    mag[i].push(c.mag());
                    phase[i].push(c.phase().to_degrees());
                }
            }
            let series: Vec<Value> = names
                .iter()
                .enumerate()
                .map(|(i, name)| json!({ "name": name, "magnitude": mag[i], "phase": phase[i] }))
                .collect();
            let mut result_meta = meta(started.elapsed().as_secs_f64() * 1e3, &mut meta_extra);
            result_meta["stimulus"] = match ac_in {
                Some(net) if !net.is_empty() => json!({
                    "kind": "current",
                    "net": net,
                    "magnitude_A": 1.0,
                }),
                _ => json!({ "kind": "source-defined" }),
            };
            let mut out = json!({
                "kind": "ac",
                "frequencies": freqs,
                "series": series,
                "meta": result_meta,
            });
            let block = measurements_block(deck_text, &names, None, Some((&freqs, &ac_rows)))?;
            out["measurements"] = block["measurements"].clone();
            out["failed"] = block["failed"].clone();
            out["db_floor_db"] = block["db_floor_db"].clone();
            out["psd"] = json!(null);
            Ok(out)
        }
        other => Err(format!("unknown analysis kind: {other}")),
    }
}

/// Structured circuit description for the schematic preview graph.
fn source_info_blocking(path: Option<String>, text: Option<String>) -> Result<Value, String> {
    let loaded = load_source(path.as_deref(), text.as_deref())?;
    let directives = directives_of(&loaded);
    let (mut graph, diagnostics, partial) = match loaded {
        Loaded::Project(p, title, diagnostics) => {
            (project_graph(&p, &title), diagnostics, !p.is_complete())
        }
        Loaded::Netlist(sch, title, diagnostics, _) => {
            (schematic_graph(&sch, &title), diagnostics, false)
        }
    };
    graph["diagnostics"] = json!(diagnostics);
    // What the deck asked for, so the panel can show it next to the fields that
    // override it (04-A14): a user must be able to see that `.tran 1u 20m` in the
    // editor is the value being run, not decoration.
    graph["directives"] = directives.to_json();
    // Seam 4: a sheet the importer read only in part. The canvas then shows a
    // subset of the design, and the panel has to say so — `parity` turns the same
    // flag into a difference rather than a pass.
    graph["partial"] = json!(partial);
    Ok(graph)
}

#[tauri::command]
async fn source_info(path: Option<String>, text: Option<String>) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || source_info_blocking(path, text))
        .await
        .map_err(|e| format!("source loader failed: {e}"))?
}

/// Run an analysis over a file path or inline netlist text.
#[allow(clippy::too_many_arguments)]
fn analyze_source_blocking(
    path: Option<String>,
    text: Option<String>,
    kind: String,
    dt: Option<f64>,
    tstop: Option<f64>,
    fstart: Option<f64>,
    fstop: Option<f64>,
    points: Option<usize>,
    ac_in: Option<String>,
    overrides: Option<HashMap<String, f64>>,
    wipers: Option<HashMap<String, f64>>,
    switches: Option<HashMap<String, bool>>,
    uic: Option<bool>,
    psd_node: Option<String>,
) -> Result<Value, String> {
    let overrides = overrides.unwrap_or_default();
    let wipers = wipers.unwrap_or_default();
    let switches = switches.unwrap_or_default();
    let loaded = load_source(path.as_deref(), text.as_deref())?;
    let directives = directives_of(&loaded);
    // The same flag `source_info` publishes, on the same run: a result computed
    // over a subset of the sheet carries the subset's own name (seam 4).
    let partial = match &loaded {
        Loaded::Project(p, _, _) => !p.is_complete(),
        Loaded::Netlist(_, _, _, _) => false,
    };
    // `.meas` lives in the source text, which a project or a sheet does not have;
    // `None` there means "no measurements", not "no analysis" (04-B4).
    let deck_text = match &loaded {
        Loaded::Netlist(_, _, _, _) => text.clone(),
        Loaded::Project(..) => None,
    };
    let sch = match loaded {
        Loaded::Project(mut p, _, _) => {
            apply_overrides(&mut p, &overrides, &wipers, &switches);
            p.compile()?
        }
        Loaded::Netlist(s, _, _, _) => s,
    };
    let mut result = analyze_schematic(
        &sch,
        &kind,
        dt,
        tstop,
        fstart,
        fstop,
        points,
        ac_in.as_deref(),
        directives,
        uic,
        deck_text.as_deref(),
        psd_node.as_deref(),
    )?;
    if partial {
        result["meta"]["partial"] = json!(true);
    }
    Ok(result)
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn analyze_source(
    path: Option<String>,
    text: Option<String>,
    kind: String,
    dt: Option<f64>,
    tstop: Option<f64>,
    fstart: Option<f64>,
    fstop: Option<f64>,
    points: Option<usize>,
    ac_in: Option<String>,
    overrides: Option<HashMap<String, f64>>,
    wipers: Option<HashMap<String, f64>>,
    switches: Option<HashMap<String, bool>>,
    uic: Option<bool>,
    psd_node: Option<String>,
) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        analyze_source_blocking(
            path, text, kind, dt, tstop, fstart, fstop, points, ac_in, overrides, wipers, switches,
            uic, psd_node,
        )
    })
    .await
    .map_err(|e| format!("analysis worker failed: {e}"))?
}

/// Re-export a circuit as canonical netlist text (useful after import).
fn export_netlist_blocking(
    path: Option<String>,
    text: Option<String>,
    overrides: Option<HashMap<String, f64>>,
    wipers: Option<HashMap<String, f64>>,
    switches: Option<HashMap<String, bool>>,
) -> Result<String, String> {
    let overrides = overrides.unwrap_or_default();
    let wipers = wipers.unwrap_or_default();
    let switches = switches.unwrap_or_default();
    let (sch, _) = load_schematic(
        path.as_deref(),
        text.as_deref(),
        &overrides,
        &wipers,
        &switches,
    )?;
    Ok(to_netlist(&sch))
}

#[tauri::command]
async fn export_netlist(
    path: Option<String>,
    text: Option<String>,
    overrides: Option<HashMap<String, f64>>,
    wipers: Option<HashMap<String, f64>>,
    switches: Option<HashMap<String, bool>>,
) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        export_netlist_blocking(path, text, overrides, wipers, switches)
    })
    .await
    .map_err(|e| format!("netlist export worker failed: {e}"))?
}

/// The file kinds this app writes. `save_text` is the only command that touches
/// the filesystem, and it writes what the front end asks it to write — so the set
/// of endings it accepts is the whole of what this application can produce, and
/// anything else is a call that is not one of ours (04-A15).
const EXPORT_SUFFIXES: &[&str] = &["csv", "json", "cir", "svg"];

/// Write text (CSV / netlist / SVG) to a path chosen in the front end.
///
/// **Trust model, stated because it is not enforced by the ACL.** Tauri v2's
/// capability files gate *plugin* commands; a command registered through
/// `generate_handler!` is callable from any webview of the app, so no permission
/// list covers this one. The front end always takes the path from the save
/// dialog (`pickSavePath` in `ui/src/lib/api.ts`) and the app ships no remote
/// content (see the CSP in `tauri.conf.json`), so the path is a trusted input —
/// and it is only *used* as one after three checks the dialog cannot make
/// necessary: the path is non-empty, its directory exists, and its extension is one
/// this app produces. A `.sh` is refused even though the caller is trusted, because
/// nothing here ever needed to write one.
///
/// The stronger fix — the back end opening the dialog itself, so no path crosses
/// the boundary — is recorded as not taken: it cannot be verified without launching
/// the application, and an unverifiable rewrite of the one filesystem call is
/// worse than a documented one.
#[tauri::command]
async fn save_text(path: String, contents: String) -> Result<(), String> {
    if let Some(reason) = check_save_target(&path) {
        return Err(reason);
    }
    tauri::async_runtime::spawn_blocking(move || {
        fs::write(&path, contents).map_err(|e| format!("write {path}: {e}"))
    })
    .await
    .map_err(|e| format!("save worker failed: {e}"))?
}

/// The three checks [`save_text`] makes before it writes, separated so a test can
/// run them without the Tauri runtime. `None` means the write may go ahead.
fn check_save_target(path: &str) -> Option<String> {
    if path.trim().is_empty() {
        return Some("save_text needs a path (pick one with the save dialog)".to_string());
    }
    let target = Path::new(path);
    let suffix = target
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    if !EXPORT_SUFFIXES.contains(&suffix.as_str()) {
        return Some(format!(
            "refusing to write '{path}': this app only writes {}",
            EXPORT_SUFFIXES
                .iter()
                .map(|s| format!("*.{s}"))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    if target.is_dir() {
        return Some(format!("refusing to write '{path}': it is a directory"));
    }
    match target.parent() {
        Some(dir) if dir.as_os_str().is_empty() || dir.is_dir() => None,
        Some(dir) => Some(format!(
            "refusing to write '{path}': {} is not a directory",
            dir.display()
        )),
        None => None,
    }
}

#[tauri::command]
fn parse_engineering_value(value: String) -> Result<f64, String> {
    schemkit_core::unit::parse_value(&value).map_err(|e| e.to_string())
}

/// A schematic path passed on the command line (`schemkit-ui foo.kicad_sch`),
/// so the app can be launched directly on a file.
#[tauri::command]
fn startup_path() -> Option<String> {
    std::env::args()
        .nth(1)
        .filter(|a| !a.starts_with('-') && std::path::Path::new(a).exists())
}

/// Built-in example circuits shipped with the app.
#[tauri::command]
fn list_demos() -> Vec<Value> {
    let demos: &[(&str, &str, &str, &str)] = &[
        (
            "rc_lowpass",
            "RC low-pass filter",
            "ac",
            "* RC low-pass: passband 1 V, -3 dB near 15.9 Hz\nV1 in 0 DC 0 AC 1\nR1 in mid 1k\nC1 mid 0 10u\n.end",
        ),
        (
            "divider",
            "Resistive divider",
            "dc",
            "* 10 V across a 1k / 2k divider\nV1 in 0 DC 10\nR1 in mid 1k\nR2 mid 0 2k\n.end",
        ),
        (
            "rc_step",
            "RC step response",
            "tran",
            "* 5 V step charging 10 uF through 1 k\nV1 in 0 DC 0 AC 0 WAVE PULSE 0 5 0 1u 1u 1 1\nR1 in mid 1k\nC1 mid 0 10u\n.end",
        ),
        (
            "rectifier",
            "Half-wave rectifier",
            "tran",
            "* 50 Hz sine through a diode into a load\nV1 in 0 DC 0 AC 0 WAVE SINE 0 5 50 0 0\nD1 in out IS=1e-12 VT=25.85m\nR1 out 0 1k\n.end",
        ),
        (
            "rlc",
            "RLC ringing",
            "tran",
            "* Series RLC excited by a step\nV1 in 0 DC 0 AC 0 WAVE PULSE 0 1 0 1n 1n 10 20\nR1 in a 10\nL1 a b 1m\nC1 b 0 1u\n.end",
        ),
        (
            "bsrc_vca",
            "Behavioural VCA (B source)",
            "ac",
            "* gm-cell: an OTA whose output current is set by a control voltage\n\
* I(out) = gm * (V(in+) - V(in-)), so the gain follows V(ctl)\n\
Vctl ctl 0 DC 1\n\
Vin inp 0 DC 0 AC 1\n\
B1 out 0 I = V(ctl)*1m*V(inp)\n\
R1 out 0 10k\n\
C1 out 0 1n\n\
.end",
        ),
        (
            "vcvs_amp",
            "VCVS amplifier",
            "dc",
            "* Ideal ×10 voltage amplifier\nV1 in 0 DC 1\nR1 in 0 1k\nE1 out 0 in 0 10\nR2 out 0 1k\n.end",
        ),
        (
            "cccs_mirror",
            "CCCS current mirror",
            "dc",
            "* Sense current through V2, mirrored ×10\nV1 in 0 DC 1\nR1 in q 1k\nV2 q 0 DC 0\nF1 out 0 V2 10\nR2 out 0 100\n.end",
        ),
        (
            "sine_bias",
            "Sine + DC bias",
            "tran",
            "* 1 kHz, 2 V amplitude about a 2.5 V bias\nV1 in 0 DC 2.5 AC 0 WAVE SINE 2.5 2 1000 0 0\nR1 in out 1k\nC1 out 0 100n\n.end",
        ),
    ];
    demos
        .iter()
        .map(|(id, name, kind, text)| json!({ "id": id, "name": name, "kind": kind, "text": text }))
        .collect()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![
            source_info,
            analyze_source,
            export_netlist,
            save_text,
            parse_engineering_value,
            list_demos,
            startup_path
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engineering_suffixes() {
        assert_eq!(fmt_eng(1000.0, "Ω"), "1 kΩ");
        assert_eq!(fmt_eng(10e-6, "F"), "10 µF");
        assert_eq!(fmt_eng(5.0, "V"), "5 V");
        assert_eq!(fmt_eng(0.0, "A"), "0 A");
    }

    #[test]
    fn no_connect_net_is_hidden() {
        let path = std::env::temp_dir().join("schemkit_nc_test.kicad_sch");
        let src = r#"(kicad_sch (version 20230121) (generator kicad_sch)
  (symbol (lib_id "Device:R") (at 100 100 0)
    (property "Reference" "R1") (property "Value" "1k")
    (pin "1" (at 95 100 180)) (pin "2" (at 105 100 0)))
  (no_connect (at 95 100))
  (no_connect (at 105 100))
)"#;
        std::fs::write(&path, src).unwrap();
        let p = parse_kicad_sch(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let g = project_graph(&p, "t");
        let nets: Vec<&str> = g["nets"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        assert_eq!(nets, vec!["0"], "no-connect nets must be hidden: {nets:?}");
    }

    #[test]
    fn project_import_diagnostics_reach_source_info() {
        let path = std::env::temp_dir().join(format!(
            "schemkit_diagnostics_{}_{}.kicad_sch",
            std::process::id(),
            line!()
        ));
        let source = r#"(kicad_sch
  (symbol (lib_id "Device:FerriteBead") (at 100 100 0)
    (property "Reference" "FB1") (property "Value" "FerriteBead")
    (pin "1" (at 95 100 0)) (pin "2" (at 105 100 0))))"#;
        std::fs::write(&path, source).unwrap();
        let graph = source_info_blocking(Some(path.to_str().unwrap().to_string()), None).unwrap();
        assert!(
            graph["diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .any(|diagnostic| diagnostic.as_str().unwrap().contains("ferrite bead"))
        );
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn graph_has_components_and_nets() {
        let (sch, _) = load_schematic(
            None,
            Some("V1 in 0 DC 5\nR1 in mid 1k\nC1 mid 0 10u\n.end"),
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
        )
        .unwrap();
        let g = schematic_graph(&sch, "test");
        assert_eq!(g["nets"].as_array().unwrap().len(), 3);
        assert_eq!(g["components"].as_array().unwrap().len(), 3);
        assert_eq!(g["components"][1]["kind"], "resistor");
    }

    #[test]
    fn dc_analysis_runs() {
        let (sch, _) = load_schematic(
            None,
            Some("V1 in 0 DC 10\nR1 in mid 1k\nR2 mid 0 2k\n.end"),
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
        )
        .unwrap();
        let out = analyze_schematic(
            &sch,
            "dc",
            None,
            None,
            None,
            None,
            None,
            None,
            Directives::default(),
            None,
            None,
            None,
        )
        .unwrap();
        assert_eq!(out["kind"], "dc");
        let v = out["node_voltages"]["mid"].as_f64().unwrap();
        assert!((v - 6.6667).abs() < 1e-3, "got {v}");
    }

    #[test]
    fn ac_injection_excites_network() {
        // R1 a->b, C1 b->gnd. Without a source the AC sweep is dead; injecting
        // 1 A at `a` must excite it. A current source avoids conflicts with
        // ideal (zero-impedance) op-amp outputs.
        let mut s = Schematic::new();
        let a = s.net_index("a");
        let b = s.net_index("b");
        s.add(Component::Resistor {
            name: "R1".into(),
            n1: a,
            n2: b,
            ohms: 1000.0,
        });
        s.add(Component::Capacitor {
            name: "C1".into(),
            n1: b,
            n2: 0,
            farads: 1e-6,
        });

        let peak = |v: &Value| {
            v["series"]
                .as_array()
                .unwrap()
                .iter()
                .flat_map(|s| s["magnitude"].as_array().unwrap().iter())
                .filter_map(|m| m.as_f64())
                .fold(0.0_f64, f64::max)
        };

        let with = analyze_schematic(
            &s,
            "ac",
            None,
            None,
            Some(1.0),
            Some(1e5),
            Some(4),
            Some("a"),
            Directives::default(),
            None,
            None,
            None,
        )
        .unwrap();
        assert!(peak(&with) > 0.5, "injection should excite: {with}");
        assert_eq!(with["meta"]["stimulus"]["kind"], "current");
        assert_eq!(with["meta"]["stimulus"]["magnitude_A"], 1.0);

        let without = analyze_schematic(
            &s,
            "ac",
            None,
            None,
            Some(1.0),
            Some(1e5),
            Some(4),
            None,
            Directives::default(),
            None,
            None,
            None,
        )
        .unwrap();
        assert!(peak(&without) < 1e-6, "no injection => no excitation");
    }

    #[test]
    fn overrides_change_component_value() {
        let path = std::env::temp_dir().join("schemkit_ovr_test.kicad_sch");
        let src = r#"(kicad_sch (version 20230121) (generator kicad_sch)
  (symbol (lib_id "Device:R") (at 100 100 0)
    (property "Reference" "R1") (property "Value" "1k")
    (pin "1" (at 95 100 180)) (pin "2" (at 105 100 0)))
  (symbol (lib_id "Device:R") (at 200 100 0)
    (property "Reference" "R2") (property "Value" "1k")
    (pin "1" (at 195 100 180)) (pin "2" (at 205 100 0)))
  (wire (pts (xy 105 100) (xy 195 100)))
)"#;
        std::fs::write(&path, src).unwrap();
        let mut ov = HashMap::new();
        ov.insert("R2".to_string(), 4700.0);
        let (sch, _) = load_schematic(
            Some(path.to_str().unwrap()),
            None,
            &ov,
            &HashMap::new(),
            &HashMap::new(),
        )
        .unwrap();
        let r2 = sch.components.iter().find(|c| c.name() == "R2").unwrap();
        match r2 {
            Component::Resistor { ohms, .. } => assert!((*ohms - 4700.0).abs() < 1e-9),
            _ => panic!("expected resistor"),
        }
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn path_loader_resolves_includes() {
        let dir = std::env::temp_dir().join(format!("schemkit-ui-loader-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let child = dir.join("child.cir");
        let parent = dir.join("parent.cir");
        std::fs::write(&child, "R1 in out 1k\nR2 out 0 1k\n").unwrap();
        std::fs::write(&parent, ".include child.cir\nV1 in 0 DC 1\n.end\n").unwrap();
        let loaded = load_source(Some(parent.to_str().unwrap()), None).unwrap();
        let Loaded::Netlist(sch, _, diagnostics, _) = loaded else {
            panic!("expected netlist");
        };
        assert_eq!(
            sch.nets.iter().map(|n| n.name.as_str()).collect::<Vec<_>>(),
            vec!["0", "in", "out"]
        );
        assert!(diagnostics.is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn graph_preserves_terminal_order_and_values() {
        let mut s = Schematic::new();
        let c = s.net_index("c");
        let b = s.net_index("b");
        let e = s.net_index("e");
        s.add(Component::Resistor {
            name: "R1".into(),
            n1: c,
            n2: 0,
            ohms: 1000.0,
        });
        s.add(Component::Bjt {
            name: "Q1".into(),
            nc: c,
            nb: b,
            ne: e,
            npn: true,
            is: 1e-14,
            bf: 100.0,
            br: 1.0,
            vaf: 0.0,
            cje: 0.0,
            cjc: 0.0,
            cjs: 0.0,
            rb: 0.0,
            rc: 0.0,
            re: 0.0,
            tf: 0.0,
            tr: 0.0,
            ise: 0.0,
            isc: 0.0,
            ikf: 0.0,
            ikr: 0.0,
            nf: 1.0,
            nr: 1.0,
            ne_coef: 1.5,
            nc_coef: 2.0,
            internal: None,
        });
        let graph = schematic_graph(&s, "test");
        let components = graph["components"].as_array().unwrap();
        assert_eq!(components[0]["value_num"], 1000.0);
        assert_eq!(components[1]["pins"], json!(["c", "b", "e"]));
        assert_eq!(components[1]["pin_labels"], json!(["C", "B", "E"]));
        assert_eq!(components[1]["synthetic"], false);
    }

    #[test]
    fn analysis_rejects_invalid_limits_and_nonfinite_data() {
        let (s, _) = load_schematic(
            None,
            Some("V1 in 0 DC 5\nR1 in out 0\nR2 out 0 1k\n.end"),
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
        )
        .unwrap();
        // A 0 ohm resistor is a short (SPICE decks use it as one), not an error:
        // the analysis must succeed and report a finite, equal-potential pair.
        let dc = analyze_schematic(
            &s,
            "dc",
            None,
            None,
            None,
            None,
            None,
            None,
            Directives::default(),
            None,
            None,
            None,
        )
        .unwrap();
        let node_values = dc["node_voltages"].as_object().expect("node voltages");
        let get = |n: &str| {
            node_values
                .get(n)
                .and_then(|v| v.as_f64())
                .expect("finite node voltage")
        };
        assert!(
            (get("in") - get("out")).abs() < 1e-6,
            "0 ohm must be a short: {node_values:?}"
        );
        assert!(
            analyze_schematic(
                &s,
                "ac",
                None,
                None,
                Some(1.0),
                Some(2.0),
                Some(MAX_AC_POINTS + 1),
                None,
                Directives::default(),
                None,
                None,
                None,
            )
            .is_err()
        );
        assert!(
            analyze_schematic(
                &s,
                "ac",
                None,
                None,
                Some(1.0),
                Some(2.0),
                Some(2),
                Some("missing"),
                Directives::default(),
                None,
                None,
                None,
            )
            .is_err()
        );
        assert!(
            analyze_schematic(
                &s,
                "tran",
                Some(1e-12),
                Some(1.0),
                None,
                None,
                None,
                None,
                Directives::default(),
                None,
                None,
                None,
            )
            .is_err()
        );
    }

    /// A zero-magnitude node has no phase at all: the engine returns NaN and
    /// `json!` writes `null`, so the front end must not present a 0° trace for
    /// a node that carries no AC response.
    #[test]
    fn ac_injection_rejects_ground_and_missing_nets() {
        let (s, _) = load_schematic(
            None,
            Some("V1 in 0 DC 5\nR1 in mid 1k\nC1 mid 0 10u\n.end"),
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
        )
        .unwrap();
        let ground = analyze_schematic(
            &s,
            "ac",
            None,
            None,
            Some(1.0),
            Some(1e5),
            Some(4),
            Some("0"),
            Directives::default(),
            None,
            None,
            None,
        )
        .unwrap_err();
        assert!(ground.contains("ground"), "{ground}");
        assert!(
            analyze_schematic(
                &s,
                "ac",
                None,
                None,
                Some(1.0),
                Some(1e5),
                Some(4),
                Some("nope"),
                Directives::default(),
                None,
                None,
                None,
            )
            .is_err()
        );
        // Injecting into a real net still works and excites the network.
        let ok = analyze_schematic(
            &s,
            "ac",
            None,
            None,
            Some(1.0),
            Some(1e5),
            Some(4),
            Some("in"),
            Directives::default(),
            None,
            None,
            None,
        )
        .unwrap();
        assert_eq!(ok["meta"]["stimulus"]["kind"], "current");
    }

    #[test]
    fn engineering_value_command_uses_core_parser() {
        assert_eq!(parse_engineering_value("1Meg".into()).unwrap(), 1e6);
        assert!(parse_engineering_value("1Q".into()).is_err());
    }

    /// Every `SourceWaveform` must have a preview note: the enum grew `Exp` and
    /// `Sffm` (WB-02) and an unhandled variant is a compile error here, so the
    /// real risk is a *blank or wrong* note reaching the canvas.
    #[test]
    fn every_source_waveform_has_a_preview_note() {
        let waves = [
            ("dc", SourceWaveform::Dc, None::<&str>),
            (
                "pulse",
                SourceWaveform::Pulse {
                    v1: 0.0,
                    v2: 1.0,
                    td: 0.0,
                    tr: 1e-6,
                    tf: 1e-6,
                    pw: 1e-3,
                    period: 2e-3,
                },
                Some("pulse 0→1 V, T=2 ms"),
            ),
            (
                "sine",
                SourceWaveform::Sine {
                    vo: 0.0,
                    va: 1.0,
                    freq: 1e3,
                    td: 0.0,
                    theta: 0.0,
                },
                Some("sine 1 V @ 1 kHz"),
            ),
            (
                "pwl",
                SourceWaveform::Pwl {
                    points: vec![(0.0, 0.0), (1e-3, 1.0)],
                },
                Some("PWL, 2 points"),
            ),
            (
                "exp",
                SourceWaveform::Exp {
                    v1: 0.0,
                    v2: 1.0,
                    td1: 0.5e-6,
                    tau1: 1e-6,
                    td2: 3e-6,
                    tau2: 2e-6,
                },
                Some("exp 0 V→1 V, tau 1 µs/2 µs"),
            ),
            (
                "sffm",
                SourceWaveform::Sffm {
                    vo: 0.0,
                    va: 1.0,
                    fc: 1e3,
                    mdfs: 5.0,
                    fs: 100.0,
                },
                Some("sffm 1 V @ 1 kHz, mod 100 Hz"),
            ),
        ];
        for (tag, wave, expect) in waves {
            assert_eq!(wave_note(&wave).as_deref(), expect, "{tag}");
        }
    }

    /// `EXP`/`SFFM` decks must reach the canvas: the note has to travel through
    /// both value-text paths (netlist `Component` and KiCad `ProjectComponent`).
    #[test]
    fn exp_and_sffm_sources_reach_the_preview_value_text() {
        for (deck, expect) in [
            (
                "V1 in 0 DC 0 EXP(0 1 0.5u 1u 3u 2u)",
                "exp 0 V→1 V, tau 1 µs/2 µs",
            ),
            (
                "V1 in 0 DC 0 SFFM(0 1 1k 5 100)",
                "sffm 1 V @ 1 kHz, mod 100 Hz",
            ),
        ] {
            let (sch, _) = load_schematic(
                None,
                Some(deck),
                &HashMap::new(),
                &HashMap::new(),
                &HashMap::new(),
            )
            .unwrap_or_else(|e| panic!("{deck}: {e}"));
            let value_text_of_deck = value_text(&sch.components[0]);
            assert_eq!(
                value_text_of_deck,
                format!("0 V ({expect})"),
                "netlist preview: {deck}"
            );
            let graph = schematic_graph(&sch, "t");
            assert_eq!(graph["components"][0]["value"], value_text_of_deck);

            let wave = match &sch.components[0] {
                Component::VoltageSource { wave, .. } => wave.clone(),
                other => panic!("expected a voltage source, got {other:?}"),
            };
            let p = ProjectComponent {
                id: "V1".into(),
                kind: ComponentKind::VoltageSource,
                value: 0.0,
                value_text: String::new(),
                ac_mag: 0.0,
                ac_phase: 0.0,
                params: std::collections::HashMap::new(),
                wave: Some(wave),
                sense: String::new(),
                nets: vec!["in".into(), "0".into()],
                x: 0.0,
                y: 0.0,
                rotation: 0.0,
                pin_pts: vec![],
                pin_labels: vec![],
                shapes: vec![],
                wiper: 0.5,
                closed: true,
                synthetic: false,
            };
            assert_eq!(
                project_value_text(&p),
                format!("0 V ({expect})"),
                "kicad preview: {deck}"
            );
        }
    }

    // -----------------------------------------------------------------
    // Wave C — WC-04, the UI half of the CLI/UI leftovers
    // -----------------------------------------------------------------

    /// `5u` and `5e-6` are the same number and not the same `f64`; a test that says
    /// `assert_eq!` on a parsed engineering suffix is testing the suffix parser, not
    /// the thing it is here to check.
    fn assert_close(got: Option<f64>, want: f64, what: &str, whole: &Value) {
        let got = got.unwrap_or_else(|| panic!("{what} must be a number: {whole}"));
        assert!(
            (got - want).abs() <= want.abs() * 1e-12 + f64::EPSILON,
            "{what} = {got}, expected {want}: {whole}"
        );
    }

    /// A deck whose analyses are spelled as directives, next to the same circuit
    /// with none. The two differ in exactly the thing 04-A14 is about: what the
    /// editor says versus what the engine ran.
    const DECK_WITH_DIRECTIVES: &str = "* directives\n\
V1 in 0 PULSE(0 5 0 1u 1u 1 2)\n\
R1 in out 1k\n\
C1 out 0 10u\n\
.tran 5u 5m UIC\n\
.ac 10 100k 40\n\
.end\n";

    /// 04-A14: the deck's `.tran`/`.ac`/`UIC` used to be thrown away, so half the
    /// text in the editor had no effect on the number under it and every transient
    /// started from the DC operating point even though the CLI has `--uic`.
    ///
    /// The fix is not to guess: a panel value always wins, a missing one falls back
    /// to the deck, and the result says which of the two it used (`*_from`), so a
    /// reader of the result cannot be misled about where the number came from.
    #[test]
    fn a_decks_own_directives_are_used_and_named() {
        let loaded = load_source(None, Some(DECK_WITH_DIRECTIVES)).expect("deck loads");
        let directives = directives_of(&loaded);
        let (dt, tstop) = directives.tran.expect("`.tran` must be read");
        assert!((dt - 5e-6).abs() < 1e-15, "dt = {dt}");
        assert!((tstop - 5e-3).abs() < 1e-12, "tstop = {tstop}");
        assert_eq!(directives.ac, Some((10.0, 100000.0, 40)), "{directives:?}");
        assert!(
            directives.uic,
            "`.tran ... UIC` must be read: {directives:?}"
        );
        let Loaded::Netlist(sch, _, _, _) = loaded else {
            panic!("a deck is a netlist source");
        };

        // Nothing from the panel: the deck's numbers are the numbers.
        let out = analyze_schematic(
            &sch, "tran", None, None, None, None, None, None, directives, None, None, None,
        )
        .expect("the deck's transient runs");
        assert_close(out["meta"]["used"]["dt"].as_f64(), 5e-6, "dt", &out);
        assert_eq!(out["meta"]["used"]["dt_from"], FROM_DECK, "{out}");
        assert_close(out["meta"]["used"]["tstop"].as_f64(), 5e-3, "tstop", &out);
        assert_eq!(out["meta"]["used"]["tstop_from"], FROM_DECK, "{out}");
        assert_eq!(out["meta"]["used"]["uic"], true, "{out}");
        assert_eq!(out["meta"]["used"]["uic_from"], FROM_DECK, "{out}");

        let ac = analyze_schematic(
            &sch, "ac", None, None, None, None, None, None, directives, None, None, None,
        )
        .expect("the deck's sweep runs");
        assert_eq!(ac["meta"]["used"]["fstart"], 10.0, "{ac}");
        assert_eq!(ac["meta"]["used"]["fstop"], 100000.0, "{ac}");
        assert_eq!(ac["meta"]["used"]["points"], 40, "{ac}");
        assert_eq!(ac["meta"]["used"]["points_from"], FROM_DECK, "{ac}");

        // A panel value still wins — the fallback is a fallback, not a takeover.
        let panel = analyze_schematic(
            &sch,
            "tran",
            Some(1e-5),
            Some(1e-3),
            None,
            None,
            None,
            None,
            directives,
            Some(false),
            None,
            None,
        )
        .expect("panel values run");
        assert_eq!(panel["meta"]["used"]["dt"], 1e-5, "{panel}");
        assert_eq!(panel["meta"]["used"]["dt_from"], "panel", "{panel}");
        assert_eq!(panel["meta"]["used"]["tstop"], 1e-3, "{panel}");
        assert_eq!(panel["meta"]["used"]["uic"], false, "{panel}");

        // And with neither, the documented default is used *and named* — this is
        // the state a user reaches by clearing the field, so it must be visible
        // rather than silent (04-A13).
        let bare = analyze_schematic(
            &sch,
            "tran",
            None,
            None,
            None,
            None,
            None,
            None,
            Directives::default(),
            None,
            None,
            None,
        )
        .expect("the default transient runs");
        assert_eq!(bare["meta"]["used"]["dt"], 1e-5, "{bare}");
        assert_eq!(bare["meta"]["used"]["dt_from"], "default", "{bare}");
        assert_eq!(bare["meta"]["used"]["tstop"], 0.01, "{bare}");
        assert_eq!(bare["meta"]["used"]["tstop_from"], "default", "{bare}");
    }

    /// 04-A13, the other half: a run must *say* which parameters it used, so a
    /// cleared field cannot hide behind a silent default. Before this, `meta` held
    /// only `components`/`nets`/`elapsed_ms` and there was nowhere for the numbers
    /// to travel even if the front end wanted to show them.
    #[test]
    fn a_result_names_every_parameter_it_ran_with() {
        let (sch, _, _) = load_source(None, Some(DECK_WITH_DIRECTIVES))
            .map(|loaded| {
                let directives = directives_of(&loaded);
                match loaded {
                    Loaded::Project(p, t, _) => (p.compile().unwrap(), t, directives),
                    Loaded::Netlist(s, t, _, d) => (s, t, d),
                }
            })
            .expect("deck loads");
        let tran = analyze_schematic(
            &sch,
            "tran",
            None,
            None,
            None,
            None,
            None,
            None,
            Directives::default(),
            None,
            None,
            None,
        )
        .expect("transient");
        for key in ["dt", "dt_from", "tstop", "tstop_from", "uic", "uic_from"] {
            assert!(
                tran["meta"]["used"].get(key).is_some(),
                "tran meta.used must carry {key}: {tran}"
            );
        }
        let ac = analyze_schematic(
            &sch,
            "ac",
            None,
            None,
            None,
            None,
            None,
            None,
            Directives::default(),
            None,
            None,
            None,
        )
        .expect("sweep");
        for key in [
            "fstart",
            "fstart_from",
            "fstop",
            "fstop_from",
            "points",
            "points_from",
        ] {
            assert!(
                ac["meta"]["used"].get(key).is_some(),
                "ac meta.used must carry {key}: {ac}"
            );
        }
        // An out-of-range panel value must be refused with the numbers in the
        // message, not with a generic sentence: the user has to know which of the
        // four fields is wrong, and with which value.
        let bad = analyze_schematic(
            &sch,
            "ac",
            None,
            None,
            Some(1.0),
            Some(1e9),
            Some(MAX_AC_POINTS + 1),
            None,
            Directives::default(),
            None,
            None,
            None,
        )
        .expect_err("2001 points is over the limit");
        assert!(
            bad.contains(&format!("points={}", MAX_AC_POINTS + 1)),
            "{bad}"
        );
        assert!(bad.contains("fstop=1000000000"), "{bad}");
        assert!(bad.contains("fstart=1"), "{bad}");
    }

    /// 04-B11: `text` used to win over `path` in silence, so a command that passed
    /// both was answered about a document the caller had not named.
    #[test]
    fn a_source_is_either_a_path_or_a_text_never_both() {
        let path = std::env::temp_dir().join(format!("schemkit-both-{}.cir", std::process::id()));
        std::fs::write(&path, "V1 in 0 DC 1\nR1 in 0 1k\n.end").unwrap();
        let err = load_source(
            Some(path.to_str().unwrap()),
            Some("V1 in 0 DC 2\nR1 in 0 1k\n.end"),
        )
        .err()
        .expect("both must be refused");
        assert!(err.contains("either path or text"), "{err}");
        assert!(err.contains("not both"), "{err}");
        // Each on its own is unchanged.
        assert!(
            load_source(Some(path.to_str().unwrap()), None)
                .map(|l| matches!(l, Loaded::Netlist(..)))
                .unwrap_or(false)
        );
        assert!(
            load_source(None, Some("V1 in 0 DC 2\nR1 in 0 1k\n.end"))
                .map(|l| matches!(l, Loaded::Netlist(..)))
                .unwrap_or(false)
        );
        let neither = load_source(None, None)
            .err()
            .expect("neither must be refused");
        assert!(neither.contains("no path or text"), "{neither}");
        let _ = std::fs::remove_file(path);
    }

    /// Seam 4: `Project::partial` has to reach the person looking at the canvas,
    /// not stay a struct field. `source_info` publishes it and the analysis result
    /// carries it, because a subset of a sheet that reads like the whole sheet is
    /// the same false all-clear `parity` was fixed for.
    #[test]
    fn a_partially_imported_sheet_is_flagged_in_both_answers() {
        let path = std::env::temp_dir().join(format!("schemkit-partial-{}.skproj", line!()));
        std::fs::write(
            &path,
            r#"{"title":"partial","partial":true,
  "import_diagnostics":["this sheet has no symbols; nothing to import"],
  "components":[{"id":"R1","kind":"Resistor","value":1000,"nets":["in","0"],"x":100,"y":100}],
  "wires":[]}"#,
        )
        .unwrap();
        let p = path.to_str().unwrap().to_string();
        let graph = source_info_blocking(Some(p.clone()), None).expect("the project loads");
        assert_eq!(graph["partial"], true, "{graph}");
        assert!(
            graph["diagnostics"]
                .as_array()
                .is_some_and(|d| !d.is_empty()),
            "the reason must be in the document: {graph}"
        );

        let run = analyze_source_blocking(
            Some(p),
            None,
            "dc".into(),
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
        )
        .expect("DC runs on the part that was read");
        assert_eq!(run["meta"]["partial"], true, "{run}");

        // The control: a project read in full carries the flag too, as `false`, so
        // the front end has one shape to read rather than a missing key.
        let whole = std::env::temp_dir().join(format!("schemkit-whole-{}.skproj", line!()));
        std::fs::write(
            &whole,
            r#"{"title":"whole",
  "components":[
    {"id":"R1","kind":"Resistor","value":1000,"nets":["in","0"],"x":100,"y":100},
    {"id":"R2","kind":"Resistor","value":1000,"nets":["in","0"],"x":100,"y":140}],
  "wires":[]}"#,
        )
        .unwrap();
        let graph = source_info_blocking(Some(whole.to_str().unwrap().to_string()), None)
            .expect("the project loads");
        assert_eq!(graph["partial"], false, "{graph}");
        let run = analyze_source_blocking(
            Some(whole.to_str().unwrap().to_string()),
            None,
            "dc".into(),
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
        )
        .expect("DC runs");
        assert!(run["meta"]["partial"].is_null(), "{run}");
        let _ = std::fs::remove_file(path);
        let _ = std::fs::remove_file(whole);
    }

    /// 04-B4: the whole of `measure.rs` used to be CLI-only. The Tauri app had no
    /// command for `.meas`, no field in the result and no plot, so a deck with a
    /// `.meas` line in the editor drew a waveform and never showed what the line
    /// asked for.
    ///
    /// The document shape is the one `--meas-json` writes, so the two exports cannot
    /// drift: `name/value/unit/ok/error` per row and a counted `failed`.
    const MEAS_DECK: &str = "* step with two measurements, one of them impossible\n\
V1 in 0 PULSE(0 5 0 1u 1u 1 2)\n\
R1 in out 1k\n\
C1 out 0 10u\n\
.tran 5u 5m\n\
.ac 10 100k 20\n\
.meas tran vmax MAX V(out)\n\
.meas tran settle WHEN V(out)=0.5 RISE\n\
.meas tran never WHEN V(out)=9 RISE\n\
.meas ac band MAX vdb(out)\n\
.end\n";

    #[test]
    fn the_desktop_app_runs_the_measures_the_deck_asks_for() {
        let run = analyze_source_blocking(
            None,
            Some(MEAS_DECK.to_string()),
            "tran".into(),
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
        )
        .expect("the transient and its measurements run");

        let rows = run["measurements"].as_array().expect("measurements");
        // Two transient measurements; the AC one has no AC analysis in this run and
        // is therefore *not* evaluated — a measurement nobody could take is absent,
        // not present and zero.
        assert_eq!(rows.len(), 3, "{run}");
        let by_name = |name: &str| {
            rows.iter()
                .find(|r| r["name"] == name)
                .unwrap_or_else(|| panic!("{name} must be in {rows:?}"))
        };
        let vmax = by_name("vmax");
        assert_eq!(vmax["ok"], true, "{vmax}");
        assert!(vmax["value"].as_f64().is_some_and(|v| v > 0.0), "{vmax}");
        assert_eq!(vmax["unit"], "V", "{vmax}");
        assert!(vmax["error"].is_null(), "{vmax}");
        let settle = by_name("settle");
        assert_eq!(settle["ok"], true, "{settle}");
        assert_eq!(settle["unit"], "s", "{settle}");
        // The impossible one keeps its row, its reason, and a value that is not a
        // number anybody could mistake for a measurement.
        let never = by_name("never");
        assert_eq!(never["ok"], false, "{never}");
        assert_eq!(never["value"], NO_RESPONSE, "{never}");
        assert!(
            never["error"].as_str().is_some_and(|e| e.contains('9')),
            "the reason has to reach the window that shows it: {never}"
        );
        assert_eq!(run["failed"], 1, "{run}");
        assert_eq!(
            run["db_floor_db"],
            schemkit_core::measure::DB_FLOOR_DB,
            "{run}"
        );

        // The AC run evaluates the AC measurement instead.
        let ac = analyze_source_blocking(
            None,
            Some(MEAS_DECK.to_string()),
            "ac".into(),
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
        )
        .expect("the sweep runs");
        let rows = ac["measurements"].as_array().expect("measurements");
        assert_eq!(rows.len(), 1, "{ac}");
        assert_eq!(rows[0]["name"], "band", "{ac}");
        assert_eq!(rows[0]["unit"], "dB", "{ac}");
        assert_eq!(rows[0]["ok"], true, "{ac}");

        // A deck with no `.meas` still answers with the shape, so the panel has one
        // thing to read.
        let bare = analyze_source_blocking(
            None,
            Some("V1 in 0 DC 1\nR1 in 0 1k\n.end".to_string()),
            "dc".into(),
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
        )
        .expect("DC runs");
        assert_eq!(
            bare["measurements"].as_array().map(Vec::len),
            Some(0),
            "{bare}"
        );
        assert_eq!(bare["failed"], 0, "{bare}");
        assert!(bare["psd"].is_null(), "{bare}");

        // A `.meas` line the parser refuses is the whole set's failure, and it must
        // name the form instead of leaving the panel with no measurements and no
        // reason.
        let broken = analyze_source_blocking(
            None,
            Some(
                "V1 in 0 DC 1\nR1 in 0 1k\n.tran 1u 1m\n.meas tran a NOSUCHSTAT V(0)\n".to_string(),
            ),
            "tran".into(),
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
        )
        .expect_err("an unsupported form is refused");
        assert!(broken.contains("measurement parse"), "{broken}");
        assert!(broken.contains("NOSUCHSTAT"), "{broken}");
    }

    #[test]
    fn the_desktop_app_reports_a_spectral_slope_and_its_verdict() {
        // The PSD row is the same `spectral_slope_checked` verdict the CLI prints,
        // with the measurement behind it, so a band one tone owns gets
        // `tone-in-band` rather than a colour (04-D5/B).
        let tone = "* 1 kHz sine\n\
V1 in 0 SINE(0 1 1k 0 0 0)\n\
R1 in out 1k\n\
R2 out 0 1k\n\
.tran 2u 50m\n\
.end\n";
        let run = analyze_source_blocking(
            None,
            Some(tone.to_string()),
            "tran".into(),
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            Some("out".to_string()),
        )
        .expect("the transient runs");
        let psd = &run["psd"];
        assert!(psd.is_object(), "a psd row must be there: {run}");
        assert_eq!(psd["character"], "tone-in-band", "{psd}");
        assert_eq!(psd["warning"], "tone-in-band", "{psd}");
        let above = psd["in_band_peak_db_above_mean"]
            .as_f64()
            .expect("the number behind the verdict must travel too");
        assert!(
            above > schemkit_core::measure::TONE_IN_BAND_DB,
            "the tone must clear the 12 dB criterion: {above}"
        );
        assert!(psd["slope_db_per_decade"].as_f64().is_some(), "{psd}");
        assert!(psd["r2"].as_f64().is_some(), "{psd}");
        assert!(
            psd["band"].as_array().is_some_and(|b| b.len() == 2),
            "{psd}"
        );
        assert!(psd["mean_psd"].as_f64().is_some(), "{psd}");

        // An unknown node is named, not answered with an empty row.
        let missing = analyze_source_blocking(
            None,
            Some(tone.to_string()),
            "tran".into(),
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            Some("nope".to_string()),
        )
        .expect_err("an unknown psd node is refused");
        assert!(missing.contains("nope"), "{missing}");
    }

    /// 04-A13, front-end half: clearing a field must block Run with a message that
    /// names the field, not submit `undefined` and let the back end substitute a
    /// default nobody asked for.
    const APP_VIEW: &str = include_str!("../ui/src/App.svelte");

    #[test]
    fn an_empty_parameter_field_blocks_the_run_and_says_which_one() {
        assert!(
            APP_VIEW.contains("missingParameters"),
            "the panel must know which fields are empty: the guard is missing"
        );
        let guard = fn_body(APP_VIEW, "missingParameters");
        assert!(
            guard.contains("fill ") && guard.contains("dt") && guard.contains("tstop"),
            "the guard must name the fields to fill: {guard}"
        );
        // …and the run must go through it, before the command is sent.
        let run_fn = fn_body(APP_VIEW, "run");
        assert!(
            run_fn.contains("missingParameters("),
            "run() must check the fields first: {run_fn}"
        );
        // The empty-field state reaches the front end as an empty string, not as
        // the previous number: `bind:value` on a number input yields `null` for an
        // emptied field.
        assert!(
            APP_VIEW.contains("bind:value={dtField}"),
            "dt must be bound through the field state that can be empty: {APP_VIEW}"
        );
        for field in [
            "dtField",
            "tstopField",
            "fstartField",
            "fstopField",
            "pointsField",
        ] {
            assert!(
                APP_VIEW.contains(field),
                "{field} must exist: an emptied field has to be representable"
            );
        }
    }

    /// 04-A14, front-end half: the deck's directives must be visible next to the
    /// fields that override them, and `UIC` must be reachable from the panel —
    /// otherwise the editor still shows text that does nothing.
    #[test]
    fn the_panel_shows_the_decks_directives_and_offers_uic() {
        assert!(
            APP_VIEW.contains("graph?.directives"),
            "the panel must read the directives source_info publishes"
        );
        assert!(
            APP_VIEW.contains("bind:checked={uic}"),
            "UIC must be a checkbox next to dt/tstop: {APP_VIEW}"
        );
        // And the value travels to the command.
        let run_fn = fn_body(APP_VIEW, "run");
        assert!(
            run_fn.contains("uic"),
            "uic must be sent with the analysis: {run_fn}"
        );
        assert!(
            RESULTS_PANEL.contains("result?.meta?.used"),
            "the result panel must show the parameters the run actually used"
        );
    }

    /// 04-B4, front-end half: the `.meas` rows and the PSD verdict have to reach a
    /// window, or the back end computing them is still nothing a user sees.
    #[test]
    fn the_panel_shows_the_measurements_and_the_slope_verdict() {
        assert!(
            RESULTS_PANEL.contains("result?.measurements"),
            "the measurements of the run must be read: {RESULTS_PANEL}"
        );
        assert!(
            RESULTS_PANEL.contains("result?.psd"),
            "the psd row of the run must be read: {RESULTS_PANEL}"
        );
        // A failed row keeps its reason on screen — `NO_RESPONSE` alone reads as a
        // reading of "no response", which is a different statement.
        assert!(
            RESULTS_PANEL.contains("m.error"),
            "a failed measurement must show its reason: {RESULTS_PANEL}"
        );
        assert!(
            RESULTS_PANEL.contains("least-squares fit"),
            "slope and R² must be marked as derived: {RESULTS_PANEL}"
        );
        // And the type says what can actually arrive: a failed value is a marker,
        // not `number | null`.
        assert!(
            API_TS.contains("value: number | string;"),
            "the Measurement type must admit the marker: {API_TS}"
        );
        assert!(
            API_TS.contains("psdNode?: string;"),
            "the psd node must be part of the documented options: {API_TS}"
        );
        assert!(
            APP_VIEW.contains("psdNode: psdNode || undefined"),
            "the panel must send the psd node: {APP_VIEW}"
        );
    }

    const RESULTS_PANEL: &str = include_str!("../ui/src/lib/ResultsPanel.svelte");
    const API_TS: &str = include_str!("../ui/src/lib/api.ts");
    const FORMAT_TS: &str = include_str!("../ui/src/lib/format.ts");
    const TAURI_CONF: &str = include_str!("../tauri.conf.json");
    const CAPABILITIES: &str = include_str!("../capabilities/default.json");

    /// 04-A15 / 04-B9: the one command that touches the filesystem, and the CSP
    /// and permission list around it. None of this can be checked by launching the
    /// app here, so what is pinned is the decision itself: the refusal rules, the
    /// trust model in the doc comment, the CSP directives that were missing, and
    /// the fact that no core command is called from the front end.
    #[test]
    fn save_text_refuses_what_this_app_never_writes() {
        let dir = std::env::temp_dir().join(format!("schemkit-save-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // The extension list is the whole of what the front end can produce.
        for suffix in EXPORT_SUFFIXES {
            let path = dir.join(format!("ok.{suffix}"));
            let blocked = check_save_target(&path.to_string_lossy());
            assert!(blocked.is_none(), ".{suffix} must be writable: {blocked:?}");
        }
        for bad in ["script.sh", "config.json.bak", "notes", "run.exe"] {
            let path = dir.join(bad);
            let blocked = check_save_target(&path.to_string_lossy());
            assert!(blocked.is_some(), "{bad} must be refused");
        }
        assert!(
            check_save_target("").is_some(),
            "an empty path must be refused"
        );
        let missing = dir.join("gone").join("out.csv");
        assert!(
            check_save_target(&missing.to_string_lossy()).is_some(),
            "a directory that does not exist must be refused, not created"
        );
        let existing_dir = dir.join("adirectory.csv");
        std::fs::create_dir_all(&existing_dir).unwrap();
        assert!(check_save_target(&existing_dir.to_string_lossy()).is_some());
        let _ = std::fs::remove_dir_all(&dir);

        // The trust model is written down where the next reader will find it.
        let source = include_str!("../src/lib.rs");
        assert!(
            source.contains("Trust model, stated because it is not enforced by the ACL"),
            "save_text must say that the ACL does not cover it"
        );
    }

    #[test]
    fn the_window_has_a_csp_and_the_front_end_asks_for_nothing_else() {
        for directive in ["object-src 'none'", "frame-src 'none'", "base-uri 'self'"] {
            assert!(
                TAURI_CONF.contains(directive),
                "the CSP must contain {directive}: {TAURI_CONF}"
            );
        }
        assert!(
            !CAPABILITIES.contains("\"core:default\""),
            "`core:default` is nine permission sets the front end never calls: {}",
            CAPABILITIES
        );
        assert!(CAPABILITIES.contains("dialog:default"), "{CAPABILITIES}");
        // Pinned by the imports, not by a comment: the only Tauri API the front
        // end uses is `invoke` plus the dialog.
        let imports: Vec<&str> = API_TS
            .lines()
            .filter(|line| line.starts_with("import"))
            .collect();
        assert_eq!(
            imports,
            vec![
                "import { invoke } from '@tauri-apps/api/core';",
                "import { open, save } from '@tauri-apps/plugin-dialog';",
            ],
            "a new Tauri import would need a permission entry: {imports:?}"
        );
        assert!(
            !TAURI_CONF.contains("remote"),
            "the app must load no remote content: {TAURI_CONF}"
        );
    }

    /// 04-B13: one number format for the whole front end, checked against the Rust
    /// one it replaced. The two used to disagree on `1e-13` and on `0`, so this runs
    /// both over the same cases and compares the strings.
    #[test]
    fn the_one_number_formatter_agrees_with_the_rust_one() {
        let Ok(node) = std::process::Command::new("node").arg("--version").output() else {
            eprintln!("node is not installed: the front-end formatter stays unexecuted");
            return;
        };
        assert!(node.status.success());
        let dir = std::env::temp_dir().join(format!("schemkit_fmt_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("format.ts"), FORMAT_TS).unwrap();

        // The cases the audit named, plus the ones a circuit produces: 0, a
        // sub-pico value, both signs, and every suffix boundary.
        let cases: Vec<f64> = vec![
            0.0, -0.0, 1000.0, -1000.0, 1e-13, -1e-13, 10e-6, 5.0, -5.0, 1.0, 0.5, 4700.0, 1e-9,
            2.5e-12, 1e6, 3.3, -12.0,
        ];
        let units = ["Ω", "F", " V", "A", "s"];
        let mut expected = Vec::new();
        // `serde_json` and not `{:?}`: a `Vec<String>` debug-printed is a list of
        // quoted strings, and node would then read the array as one string.
        let mut requested = Vec::new();
        for v in &cases {
            for unit in units {
                expected.push(fmt_eng(*v, unit));
                requested.push(serde_json::json!([v, unit]));
            }
        }
        let cases = serde_json::Value::Array(requested).to_string();
        let script = format!(
            r#"
import {{ fmtEng }} from './format.ts';
const cases = {cases};
console.log(JSON.stringify(cases.map(([v, u]) => fmtEng(v, u))));
"#
        );
        let child = std::process::Command::new("node")
            .arg("--experimental-strip-types")
            .arg("--input-type=module")
            .arg("-e")
            .arg(&script)
            .current_dir(&dir)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .expect("node ran");
        let out = child.wait_with_output().expect("node finished");
        let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        if !out.status.success() && stderr.contains("bad option") {
            eprintln!("node is too old to run TypeScript ({stderr}): formatter unexecuted");
            let _ = std::fs::remove_dir_all(&dir);
            return;
        }
        assert!(out.status.success(), "node failed: {stderr}");
        let got: Vec<String> = serde_json::from_slice(&out.stdout).expect("json from node");
        assert_eq!(got.len(), expected.len());
        let mismatches: Vec<String> = expected
            .iter()
            .zip(got.iter())
            .filter(|(want, have)| want != have)
            .map(|(want, have)| format!("rust {want:?} vs ts {have:?}"))
            .collect();
        assert!(
            mismatches.is_empty(),
            "the two formatters disagree on {} case(s): {mismatches:?}",
            mismatches.len()
        );
        // And the two rows the audit called out by name.
        assert!(expected.contains(&"0 Ω".to_string()), "{expected:?}");
        assert!(
            expected.contains(&"1.00e-13 Ω".to_string()),
            "the sub-pico spelling must be the Rust one: {expected:?}"
        );

        // The old front-end formatter, run over the same cases: it must disagree,
        // or the test above proves nothing about the defect this module fixes. The
        // two rows below are the ones the audit named — `1e-13` and `0`.
        let old = format!(
            r#"
import {{ fmtEng }} from './format.ts';
function oldEng(v, unit) {{
  if (!isFinite(v) || v === 0) return '0';
  const a = Math.abs(v);
  const table = [[1e9,'G'],[1e6,'M'],[1e3,'k'],[1,''],[1e-3,'m'],[1e-6,'µ'],[1e-9,'n'],[1e-12,'p']];
  for (const [m, sfx] of table) if (a >= m) return `${{Math.round((v / m) * 1000) / 1000}} ${{sfx}}${{unit}}`;
  return v.toExponential(1);
}}
const cases = {cases};
console.log(JSON.stringify(cases.map(([v, u]) => oldEng(v, u))));
"#
        );
        let run = std::process::Command::new("node")
            .arg("--experimental-strip-types")
            .arg("--input-type=module")
            .arg("-e")
            .arg(&old)
            .current_dir(&dir)
            .output()
            .expect("node ran");
        if run.status.success() {
            let old_got: Vec<String> = serde_json::from_slice(&run.stdout).expect("json");
            let changed = old_got
                .iter()
                .zip(expected.iter())
                .filter(|(old, new)| old != new)
                .count();
            assert!(
                changed >= 2,
                "the old formatter must have been wrong somewhere, or this test is                  testing nothing: {old_got:?}"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    const SCHEMATIC_VIEW: &str = include_str!("../ui/src/lib/SchematicView.svelte");
    const CHART_VIEW: &str = include_str!("../ui/src/lib/Chart.svelte");
    const VIEWBOX_TS: &str = include_str!("../ui/src/lib/viewbox.ts");

    /// Body of a top-level `function name(...)` in a Svelte `<script>` block.
    fn fn_body(src: &str, name: &str) -> String {
        let at = src
            .find(&format!("function {name}("))
            .unwrap_or_else(|| panic!("no function {name}"));
        let rest = &src[at..];
        let end = rest
            .find("\n  }")
            .unwrap_or_else(|| panic!("unterminated function {name}"));
        rest[..end].to_string()
    }

    /// 04-A8: the schematic sheet is letterboxed inside the window, so the naive
    /// `dx / width * W` maps a click to the wrong place. Both the cursor mapping
    /// and the drag deltas have to go through the shared letterbox helper, and
    /// the reason the helper is needed must still be there in the markup.
    #[test]
    fn the_schematic_cursor_undoes_the_letterbox() {
        let svg = SCHEMATIC_VIEW
            .split_once("<svg\n")
            .expect("no root svg")
            .1
            .split_once(">")
            .expect("unterminated svg tag")
            .0;
        assert!(
            svg.contains("preserveAspectRatio=\"xMidYMid meet\""),
            "the letterbox premise changed: {svg}"
        );
        assert!(
            svg.contains("height=\"100%\""),
            "the letterbox premise changed: {svg}"
        );
        let to_svg = fn_body(SCHEMATIC_VIEW, "toSvg");
        assert!(
            to_svg.contains("svgToUser("),
            "toSvg must map through the letterbox helper: {to_svg}"
        );
        assert!(
            !to_svg.contains("/ r.width) * W"),
            "the letterbox-naive mapping is back: {to_svg}"
        );
        let move_ = fn_body(SCHEMATIC_VIEW, "onPointerMove");
        assert!(
            move_.contains("svgUnitsPerPixel("),
            "drag deltas need the same scale: {move_}"
        );
        assert!(
            !move_.contains("/ r.width) * W"),
            "the letterbox-naive drag delta is back: {move_}"
        );
        // Chart.svelte is the other half of the pair: it gets no letterbox today
        // only because its <svg> has no height attribute and no CSS height, so
        // the browser keeps the viewBox aspect ratio. If that ever changes the
        // helper has to be there too.
        let chart_svg = CHART_VIEW
            .split_once("<svg\n")
            .expect("no root svg")
            .1
            .split_once('>')
            .expect("unterminated svg tag")
            .0;
        assert!(
            !chart_svg.contains("height="),
            "Chart.svelte's svg gained a height and now letterboxes: {chart_svg}"
        );
        let on_move = fn_body(CHART_VIEW, "onMove");
        assert!(
            on_move.contains("svgToUser("),
            "Chart's cursor must survive a letterboxed svg: {on_move}"
        );
    }

    /// Runs the front end's own mapping module under `node` and checks the
    /// numbers the letterbox produces: an A4 sheet in a 900×520 pane.
    #[test]
    fn the_letterbox_helper_puts_a_click_on_the_sheet_under_the_cursor() {
        let Ok(node) = std::process::Command::new("node").arg("--version").output() else {
            eprintln!("node is not installed: the shipped mapping stays unexecuted");
            return;
        };
        assert!(node.status.success());
        let dir = std::env::temp_dir().join(format!("schemkit_vb_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("viewbox.ts"), VIEWBOX_TS).unwrap();
        let script = r#"
import { svgToUser, svgUnitsPerPixel, letterbox } from './viewbox.ts';
const W = 297, H = 210, bw = 900, bh = 520;      // A4 sheet, pane 900x520
const out = { letterbox: letterbox(W, H, bw, bh) };
// The browser draws the sheet at `scale`, centred; walk a row of click points
// across the sheet and map each one back.
const { scale, offsetX } = out.letterbox;
let worst = 0, points = 0;
for (const u of [0, 37.125, 148.5, 259.875, 297]) {
  const screenX = offsetX + u * scale;
  const back = svgToUser(screenX, 0, bw, bh, W, H).x;
  worst = Math.max(worst, Math.abs(back - u));
  points++;
  const naive = (screenX / bw) * W;
  out.naiveAtEdge = u === 0 ? naive - u : out.naiveAtEdge;
}
out.worst = worst;
out.points = points;
out.dragUnitsPerPixel = svgUnitsPerPixel(bw, bh, W, H);
out.dragNaiveUnitsPerPixel = W / bw;
// A collapsed element (display:none, a pane not laid out yet) used to give
// Infinity, and `tx += Infinity` never comes back.
out.degenerate = svgToUser(10, 10, 0, 0, W, H);
console.log(JSON.stringify(out));
"#;
        let run = std::process::Command::new("node")
            .arg("--experimental-strip-types")
            .arg("--input-type=module")
            .arg("-e")
            .arg(script)
            .current_dir(&dir)
            .output()
            .expect("node ran");
        let stderr = String::from_utf8_lossy(&run.stderr).into_owned();
        if !run.status.success() && stderr.contains("bad option") {
            eprintln!("node is too old to run TypeScript ({stderr}): mapping unexecuted");
            return;
        }
        let stdout = String::from_utf8_lossy(&run.stdout).into_owned();
        assert!(run.status.success(), "node failed: {stderr}");
        let v: serde_json::Value = serde_json::from_str(stdout.trim()).expect("json from node");
        let scale = v["letterbox"]["scale"].as_f64().unwrap();
        assert!(
            (scale - 520.0 / 210.0).abs() < 1e-12,
            "meet must scale by the tighter axis, got {scale}"
        );
        assert_eq!(v["points"].as_u64(), Some(5));
        assert!(
            v["worst"].as_f64().unwrap() < 1e-9,
            "a click did not converge on the symbol: {}",
            stdout
        );
        // The formula this replaced, measured on the same numbers.
        assert!(
            v["naiveAtEdge"].as_f64().unwrap() > 20.0,
            "the old mapping is expected to miss by sheet units: {stdout}"
        );
        assert!(
            (v["dragUnitsPerPixel"].as_f64().unwrap() - 210.0 / 520.0).abs() < 1e-12,
            "a one-pixel drag must move 210/520 units, not 297/900: {stdout}"
        );
        let _ = std::fs::remove_dir_all(&dir);
        let degenerate = v["degenerate"].clone();
        for axis in ["x", "y"] {
            let c = degenerate[axis]
                .as_f64()
                .unwrap_or_else(|| panic!("a collapsed element gave {axis}={}", degenerate[axis]));
            assert!(
                c.is_finite() && c.abs() < 1e6,
                "{axis}={c} is not a usable point"
            );
        }
    }
}

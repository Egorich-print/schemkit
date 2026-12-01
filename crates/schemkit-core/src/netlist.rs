//! SPICE-like netlist text format: parse and serialize.

use crate::schematic::{Component, Schematic, SourceWaveform};
use crate::unit::{format_value, parse_value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// A flattened netlist: the schematic, the text it was built from (used by the
/// CLI for `.tran`/`.ac` extraction and `--netlist-out`) and non-fatal notices.
#[derive(Debug)]
pub struct Loaded {
    pub schematic: Schematic,
    /// Flattened text: subcircuits expanded, `.param` substituted. What the CLI
    /// scans for `.tran`/`.ac`.
    pub text: String,
    /// The deck as loaded — includes inlined and `+` continuations joined, but
    /// `.title`, `.include`-resolved models, `.subckt` bodies, analysis and
    /// `.meas` directives and `*` comments all still there. [`to_deck`] writes
    /// this back out, which is what `--netlist-out` has to emit: a deck in is a
    /// deck out (decision 02:Q-06).
    pub deck: String,
    pub diagnostics: Vec<String>,
}

/// Directives that describe analysis features the engine does not implement:
/// reported instead of being dropped silently.
const NOTICE_DIRECTIVES: &[&str] = &[
    "four", "noise", "disto", "step", "temp", "tf", "pz", "sens", "ic", "nodeset", "dc",
    // `.func`/`.csparam` define user functions the expression engine has no way
    // to hold, so a call to one fails as an unknown name; the NOTICE keeps the
    // two facts connected.
    "func", "csparam",
    // `.options` carries solver settings (`reltol`, `temp`, `gmin`, `method`,
    // `itl4`, …), every one of which changes the answer, so a deck using it was
    // losing a parameter in silence (backlog-02 O-04, decision 02:Q-07 a).
    "option", "options",
];
/// Directives understood by the loader/CLI or harmless for the circuit.
const ACCEPTED_DIRECTIVES: &[&str] = &[
    "end", "ends", "endc", "endl", "global", "title", "width", "plot", "print", "save", "meas",
    "tran", "ac", "include", "inc", "lib", "subckt", "param",
    "model", // `.op` is the default analysis: a deck that only asks for it gets
    // exactly the DC operating point the CLI prints with no flags.
    "op",
];

/// Level 1 NMOS/PMOS card parameters.
#[derive(Debug, Clone, Copy)]
struct MosfetCard {
    nmos: bool,
    vth: f64,
    kp: f64,
    lambda: f64,
    gamma: f64,
    phi: f64,
    w: f64,
    l: f64,
    cgs: f64,
    cgd: f64,
    cgb: f64,
    cbd: f64,
    cbs: f64,
    bis: f64,
    pb: f64,
    rd: f64,
    rs: f64,
}

impl Default for MosfetCard {
    fn default() -> Self {
        MosfetCard {
            nmos: true,
            vth: 0.7,
            kp: 2e-5,
            lambda: 0.0,
            gamma: 0.0,
            phi: 0.6,
            w: 1e-4,
            l: 1e-4,
            cgs: 0.0,
            cgd: 0.0,
            cgb: 0.0,
            cbd: 0.0,
            cbs: 0.0,
            bis: 1e-14,
            pb: 0.8,
            rd: 0.0,
            rs: 0.0,
        }
    }
}

/// Names the engine recognised as parameters but does not model. Reporting
/// them is the difference between a card that is *mostly* used and a card that
/// is silently half-ignored.
fn report_unmodelled(diags: &mut Vec<String>, name: &str, keys: &mut Vec<String>) {
    if keys.is_empty() {
        return;
    }
    keys.sort();
    keys.dedup();
    diags.push(format!(
        ".model {name}: not modelled, values ignored: {}",
        keys.join(", ")
    ));
}

/// `.model NAME D(...)` diode cards. The engine's only knob is the thermal
/// voltage, so the ideality factor is folded into it as `vt = n·VT` (exactly
/// what a fixed-`VT` model can represent).
#[derive(Debug, Clone, Copy)]
struct DiodeCard {
    is: f64,
    vt: f64,
}

impl Default for DiodeCard {
    fn default() -> Self {
        DiodeCard {
            is: 1e-12,
            vt: crate::solver::VT,
        }
    }
}

/// `.model NAME D(...)` / `DIODE(...)` cards.
fn parse_diode_models(
    text: &str,
    params: &HashMap<String, f64>,
) -> (HashMap<String, DiodeCard>, Vec<String>) {
    let mut out = HashMap::new();
    let mut diags = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        if !line.to_ascii_lowercase().starts_with(".model") {
            continue;
        }
        let toks: Vec<&str> = line.split_whitespace().collect();
        if toks.len() < 3 {
            continue;
        }
        let name = toks[1].to_ascii_uppercase();
        let head = toks[2]
            .trim_matches(|c| c == '(' || c == ')')
            .to_ascii_uppercase();
        let kind: String = head
            .chars()
            .take_while(|c| c.is_ascii_alphabetic())
            .collect();
        if !matches!(kind.as_str(), "D" | "DIODE") {
            continue;
        }
        let mut card = DiodeCard::default();
        let mut unmodelled: Vec<String> = Vec::new();
        let mut broken = false;
        let mut pieces: Vec<String> = Vec::new();
        for (i, tok) in toks[2..].iter().enumerate() {
            let t = (*tok).to_string();
            if i == 0
                && let Some(open) = t.find('(')
            {
                // `D(IS=..)` or a bare `D`: the head is the type, the rest are
                // parameters. Anything else in the first token (`D IS=..`) is a
                // parameter too, so it must not be dropped.
                if t[..open].chars().all(|c| c.is_ascii_alphabetic()) && !t[..open].is_empty() {
                    let tail = t[open + 1..].to_string();
                    if !tail.is_empty() {
                        pieces.push(tail);
                    }
                    continue;
                }
            }
            if t == "(" || t == ")" || t == "," {
                continue;
            }
            pieces.push(t);
        }
        for piece in pieces {
            for piece in piece.split(',') {
                let piece = piece.trim();
                if piece.is_empty() {
                    continue;
                }
                let Some((k, v)) = piece.split_once('=') else {
                    continue;
                };
                // `D (IS=..)` puts the bracket on the key side; strip it so the
                // parameter is read instead of being listed as unknown.
                let k = k.trim_matches(|c: char| c == '(' || c == ')' || c == ',');
                if k.is_empty() {
                    continue;
                }
                let value = v.trim_matches(|c| c == ')' || c == '(');
                match parse_value_slot(value, params) {
                    Ok(val) => match k.to_ascii_uppercase().as_str() {
                        "IS" => card.is = val,
                        "VT" => card.vt = val,
                        "N" => card.vt = val * crate::solver::VT,
                        other => unmodelled.push(other.to_string()),
                    },
                    Err(_) => {
                        diags.push(format!(
                            ".model {name}: parameter {k} has an unreadable value '{value}'"
                        ));
                        broken = true;
                    }
                }
            }
        }
        report_unmodelled(&mut diags, &name, &mut unmodelled);
        if broken {
            diags.push(format!(
                ".model {name}: card ignored because a parameter could not be read"
            ));
            continue;
        }
        out.insert(name, card);
    }
    (out, diags)
}

/// `.model NAME LEVEL(...)` NMOS/PMOS cards (Level 1 semantics only).
fn parse_mosfet_models(
    text: &str,
    params: &HashMap<String, f64>,
) -> (HashMap<String, MosfetCard>, Vec<String>) {
    let mut out = HashMap::new();
    let mut diags = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        if !line.to_ascii_lowercase().starts_with(".model") {
            continue;
        }
        let toks: Vec<&str> = line.split_whitespace().collect();
        if toks.len() < 3 {
            continue;
        }
        let mut unmodelled: Vec<String> = Vec::new();
        let name = toks[1].to_ascii_uppercase();
        let head = toks[2]
            .trim_matches(|c| c == '(' || c == ')')
            .to_ascii_uppercase();
        let mut kind: String = head
            .chars()
            .take_while(|c| c.is_ascii_alphabetic())
            .collect();
        if !matches!(kind.as_str(), "NMOS" | "PMOS") {
            if matches!(kind.as_str(), "NPN" | "PNP" | "D" | "DIODE") {
                continue;
            }
            if kind.is_empty() {
                continue;
            }
            diags.push(format!(
                ".model {name}: type '{}' is not implemented; the card is ignored (Level 1 NMOS/PMOS only)",
                kind
            ));
            continue;
        }
        let mut card = MosfetCard {
            nmos: kind == "NMOS",
            ..MosfetCard::default()
        };
        let mut level_ok = true;
        let mut items: Vec<String> = Vec::new();
        for (i, tok) in toks[2..].iter().enumerate() {
            let t = (*tok).to_string();
            if i == 0
                && let Some(open) = t.find('(')
            {
                let head = t[..open].to_string();
                let tail = t[open + 1..].trim_end_matches(')').to_string();
                if !head.is_empty() && head.chars().all(|c| c.is_ascii_alphabetic()) {
                    if !head.eq_ignore_ascii_case(&kind) {
                        kind = head.to_ascii_uppercase();
                    }
                    if !tail.is_empty() {
                        items.push(tail);
                    }
                    continue;
                }
            }
            items.push(
                t.trim_matches(|c| c == '(' || c == ')' || c == ',')
                    .to_string(),
            );
        }
        for item in items {
            for piece in item.split(',') {
                let piece = piece.trim();
                if piece.is_empty() {
                    continue;
                }
                let Some((k, v)) = piece.split_once('=') else {
                    continue;
                };
                let Ok(val) = parse_value_slot(v.trim_matches(|c| c == ')' || c == '('), params)
                else {
                    diags.push(format!(
                        ".model {name}: parameter {} has an unreadable value '{}'",
                        k, v
                    ));
                    level_ok = false;
                    continue;
                };
                match k.to_ascii_uppercase().as_str() {
                    "LEVEL" => {
                        if (val - 1.0).abs() > 1e-9 {
                            diags.push(format!(
                                ".model {name}: LEVEL={val} is not implemented; the card is treated as Level 1"
                            ));
                        }
                    }
                    "VTO" | "VTH" => card.vth = val,
                    "KP" => card.kp = val,
                    // SPICE gives the bulk junctions the same IS; a card that sets
                    // it gets the body diodes SPICE would simulate.
                    "IS" => {
                        card.bis = val;
                    }
                    "LAMBDA" => card.lambda = val,
                    "GAMMA" => card.gamma = val,
                    "PHI" => card.phi = val,
                    "W" => card.w = val,
                    "L" => card.l = val,
                    "CGS" => card.cgs = val,
                    "CGD" => card.cgd = val,
                    "CGB" => card.cgb = val,
                    "CBD" => card.cbd = val,
                    "CBS" => card.cbs = val,
                    "PB" => card.pb = val,
                    "RD" => card.rd = val,
                    "RS" => card.rs = val,
                    other => unmodelled.push(other.to_string()),
                }
            }
        }
        if card.rd < 0.0 || card.rs < 0.0 {
            diags.push(format!(
                ".model {name}: RD/RS must not be negative; the card is ignored"
            ));
            continue;
        }
        if card.bis < 0.0 {
            diags.push(format!(
                ".model {name}: IS must not be negative; the card is ignored"
            ));
            continue;
        }
        if card.pb <= 0.0 {
            diags.push(format!(
                ".model {name}: PB must be positive; the card is ignored"
            ));
            continue;
        }
        let mut negative_cap = false;
        for (k, v) in [
            ("CGS", card.cgs),
            ("CGD", card.cgd),
            ("CGB", card.cgb),
            ("CBD", card.cbd),
            ("CBS", card.cbs),
        ] {
            if v < 0.0 {
                diags.push(format!(
                    ".model {name}: {k} must not be negative; the card is ignored"
                ));
                negative_cap = true;
            }
        }
        if negative_cap {
            continue;
        }
        report_unmodelled(&mut diags, &name, &mut unmodelled);
        if !level_ok {
            diags.push(format!(
                ".model {name}: card ignored because a parameter could not be read"
            ));
            continue;
        }
        out.insert(name, card);
    }
    (out, diags)
}

/// One `.model NAME NPN(...)` / `.model NAME PNP(...)` card.
#[derive(Debug, Clone)]
struct BjtCard {
    npn: bool,
    is: f64,
    bf: f64,
    br: f64,
    vaf: f64,
    cje: f64,
    cjc: f64,
    cjs: f64,
    rb: f64,
    rc: f64,
    re: f64,
    tf: f64,
    tr: f64,
    ise: f64,
    isc: f64,
    ikf: f64,
    ikr: f64,
    nf: f64,
    nr: f64,
    ne: f64,
    nc: f64,
}

type Models = HashMap<String, BjtCard>;

/// `.param name=value` entries (lower-cased names).
fn parse_params(text: &str) -> HashMap<String, f64> {
    let mut out = HashMap::new();
    for raw in text.lines() {
        let line = raw.trim();
        if !line.to_ascii_lowercase().starts_with(".param") {
            continue;
        }
        for tok in line.split_whitespace().skip(1) {
            if let Some((k, v)) = tok.split_once('=') {
                if let Ok(val) = parse_value(v) {
                    out.insert(k.to_ascii_lowercase(), val);
                }
            }
        }
    }
    out
}

/// Parse transistor model cards. Unknown parameters are ignored.
fn parse_models(text: &str, params: &HashMap<String, f64>) -> (Models, Vec<String>) {
    let mut out: Models = HashMap::new();
    let mut diags: Vec<String> = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        if !line.to_ascii_lowercase().starts_with(".model") {
            continue;
        }
        let toks: Vec<&str> = line.split_whitespace().collect();
        if toks.len() < 3 {
            diags.push(format!("malformed .model card: '{}'", line));
            continue;
        }
        let name = toks[1].to_ascii_uppercase();
        // `.model NAME TYPE(...)` and `.model NAME TYPE p=v p=v` describe the same
        // card: split the type off the first token, then read the parameters.
        let mut kind = String::new();
        let mut params_in: Vec<String> = Vec::new();
        for (i, tok) in toks[2..].iter().enumerate() {
            let mut t = (*tok).to_string();
            if i == 0 {
                t = t
                    .trim_matches(|c| c == '(' || c == ')' || c == ',')
                    .to_string();
                if let Some(open) = t.find('(') {
                    let head = t[..open].to_string();
                    let tail = t[open + 1..].trim_end_matches(')').to_string();
                    if !head.is_empty() && head.chars().all(|c| c.is_ascii_alphabetic()) {
                        kind = head.to_ascii_uppercase();
                        if !tail.is_empty() {
                            params_in.push(tail);
                        }
                        continue;
                    }
                }
                if t.chars().all(|c| c.is_ascii_alphabetic()) && !t.is_empty() {
                    kind = t.to_ascii_uppercase();
                    continue;
                }
            }
            params_in.push(
                t.trim_matches(|c| c == '(' || c == ')' || c == ',')
                    .to_string(),
            );
        }
        // Cards owned by another parser (or another device family) are not this
        // parser's business: stay quiet instead of crying wolf. Checked before
        // the parameters are read so a bad value in a foreign card is not
        // reported twice.
        if !matches!(kind.as_str(), "NPN" | "PNP") {
            if matches!(
                kind.as_str(),
                "NMOS" | "PMOS" | "D" | "DIODE" | "NJF" | "PJF" | "IGBT" | "SW" | "URC"
            ) {
                continue;
            }
            diags.push(format!(
                ".model {name}: type '{}' is not implemented; the card is ignored (only NPN/PNP drive transistors)",
                kind
            ));
            continue;
        }
        let (mut is, mut bf, mut br) = (1e-14, 100.0, 1.0);
        let (mut vaf, mut cje, mut cjc, mut cjs) = (0.0, 0.0, 0.0, 0.0);
        let (mut rb, mut rc, mut re) = (0.0, 0.0, 0.0);
        let (mut tf, mut tr) = (0.0, 0.0);
        let (mut ise, mut isc) = (0.0, 0.0);
        let (mut ikf, mut ikr) = (0.0, 0.0);
        let (mut nf, mut nr) = (1.0, 1.0);
        let (mut ne, mut nc) = (1.5, 2.0);
        let mut broken = false;
        let mut unmodelled: Vec<String> = Vec::new();
        for tok in &params_in {
            if tok.is_empty() {
                continue;
            }
            for item in tok.split(',') {
                let item = item.trim();
                if item.is_empty() {
                    continue;
                }
                let Some((k, v)) = item.split_once('=') else {
                    continue;
                };
                let Ok(val) = parse_value_slot(v.trim_matches(|c| c == ')' || c == '('), params)
                else {
                    diags.push(format!(
                        ".model {name}: parameter {} has an unreadable value '{}'",
                        k, v
                    ));
                    broken = true;
                    continue;
                };
                if !val.is_finite() {
                    diags.push(format!(".model {name}: parameter {} is not finite", k));
                    broken = true;
                    continue;
                }
                match k.to_ascii_uppercase().as_str() {
                    "IS" => is = val,
                    "BF" => bf = val,
                    "BR" => br = val,
                    "VAF" | "VA" => vaf = val,
                    "CJE" => cje = val,
                    "CJC" => cjc = val,
                    "CJS" | "CCS" => cjs = val,
                    "RB" => rb = val,
                    "RC" => rc = val,
                    "RE" => re = val,
                    "TF" => tf = val,
                    "TR" => tr = val,
                    "ISE" => ise = val,
                    "ISC" => isc = val,
                    "IKF" => ikf = val,
                    "IKR" => ikr = val,
                    "NF" => nf = val,
                    "NR" => nr = val,
                    "NE" => ne = val,
                    "NC" => nc = val,
                    other => unmodelled.push(other.to_string()),
                }
            }
        }
        if line.contains('(') && !line.contains(')') {
            diags.push(format!(
                ".model {name}: the parameter list is missing a closing parenthesis"
            ));
            broken = true;
        }
        if broken {
            diags.push(format!(
                ".model {name}: card ignored because a parameter could not be read"
            ));
            continue;
        }
        if rb < 0.0 || rc < 0.0 || re < 0.0 {
            diags.push(format!(
                ".model {name}: RB/RC/RE must not be negative; the card is ignored"
            ));
            continue;
        }
        if ise < 0.0 || isc < 0.0 || ikf < 0.0 || ikr < 0.0 {
            diags.push(format!(
                ".model {name}: ISE/ISC/IKF/IKR must not be negative; the card is ignored"
            ));
            continue;
        }
        if nf <= 0.0 || nr <= 0.0 || ne <= 0.0 || nc <= 0.0 {
            diags.push(format!(
                ".model {name}: NF/NR/NE/NC must be positive; the card is ignored"
            ));
            continue;
        }
        report_unmodelled(&mut diags, &name, &mut unmodelled);
        out.insert(
            name,
            BjtCard {
                npn: kind != "PNP",
                is,
                bf,
                br,
                vaf,
                cje,
                cjc,
                cjs,
                rb,
                rc,
                re,
                tf,
                tr,
                ise,
                isc,
                ikf,
                ikr,
                nf,
                nr,
                ne,
                nc,
            },
        );
    }
    (out, diags)
}

/// One transient waveform specification starting at `toks[i]`: the keyword, its
/// values, and the index of the first token after it.
///
/// Both SPICE spellings are accepted, because decks use both: `PULSE 0 1 1u` with
/// the keyword bare, and `PULSE(0 1 1u)` with the bracket glued on. `None` when
/// `toks[i]` does not start a waveform keyword.
fn wave_spec(toks: &[&str], i: usize) -> Option<(String, Vec<String>, usize)> {
    let head = *toks.get(i)?;
    let kind: String = head
        .chars()
        .take_while(char::is_ascii_alphabetic)
        .collect::<String>()
        .to_ascii_uppercase();
    if !matches!(kind.as_str(), "PULSE" | "SINE" | "PWL" | "EXP" | "SFFM") {
        return None;
    }
    let mut values = Vec::new();
    let mut j = i + 1;
    if let Some(open) = head.find('(') {
        // Bracketed form: the values are everything between the parentheses,
        // wherever the closing one happens to sit.
        let mut body = String::new();
        let mut closed = false;
        let tail = &head[open + 1..];
        match tail.find(')') {
            Some(ci) => {
                body.push_str(&tail[..ci]);
                closed = true;
            }
            None => body.push_str(tail),
        }
        while !closed && j < toks.len() {
            let t = toks[j];
            j += 1;
            match t.find(')') {
                Some(ci) => {
                    body.push(' ');
                    body.push_str(&t[..ci]);
                    closed = true;
                }
                None => {
                    body.push(' ');
                    body.push_str(t);
                }
            }
        }
        if !closed {
            return None;
        }
        values = body.split_whitespace().map(str::to_string).collect();
    } else {
        let want = match kind.as_str() {
            "PULSE" => 7,
            "SINE" => 5,
            "EXP" => 6,
            "SFFM" => 5,
            // `PWL` is variadic: it runs to the end of the line.
            _ => toks.len() - i - 1,
        };
        if toks.len() - i - 1 < want {
            return None;
        }
        values.extend(toks[i + 1..i + 1 + want].iter().map(|t| t.to_string()));
        j = i + 1 + want;
    }
    if let Some(last) = values.last_mut()
        && let Some(stripped) = last.strip_suffix(')')
    {
        *last = stripped.to_string();
    }
    Some((kind, values, j))
}

/// Values each waveform spelling defines; `PWL` is variadic and runs to the end
/// of the line.
fn wave_arity(kind: &str) -> Option<usize> {
    match kind {
        "PULSE" => Some(7),
        "SINE" => Some(5),
        "EXP" => Some(6),
        "SFFM" => Some(5),
        _ => None,
    }
}

/// Build a waveform from its keyword and values, refusing a short list by name
/// instead of guessing defaults: a deck with `PULSE(0 1 1u)` means something
/// else in every simulator.
fn build_wave(
    kind: &str,
    values: &[String],
    line: &str,
    params: &HashMap<String, f64>,
) -> Result<SourceWaveform, String> {
    if let Some(n) = wave_arity(kind)
        && values.len() < n
    {
        return Err(format!("{kind} needs {n} params: '{line}'"));
    }
    let v = |k: usize| parse_value_slot(&values[k], params);
    Ok(match kind {
        "PULSE" => SourceWaveform::Pulse {
            v1: v(0)?,
            v2: v(1)?,
            td: v(2)?,
            tr: v(3)?,
            tf: v(4)?,
            pw: v(5)?,
            period: v(6)?,
        },
        "SINE" => SourceWaveform::Sine {
            vo: v(0)?,
            va: v(1)?,
            freq: v(2)?,
            td: v(3)?,
            theta: v(4)?,
        },
        "EXP" => SourceWaveform::Exp {
            v1: v(0)?,
            v2: v(1)?,
            td1: v(2)?,
            tau1: v(3)?,
            td2: v(4)?,
            tau2: v(5)?,
        },
        "SFFM" => SourceWaveform::Sffm {
            vo: v(0)?,
            va: v(1)?,
            fc: v(2)?,
            mdfs: v(3)?,
            fs: v(4)?,
        },
        "PWL" => {
            if values.len() < 2 || values.len() % 2 != 0 {
                return Err(format!("PWL needs time/value pairs: '{line}'"));
            }
            let mut points = Vec::with_capacity(values.len() / 2);
            let mut prev = f64::NEG_INFINITY;
            for pair in values.chunks(2) {
                let (t, v) = (parse_value(&pair[0])?, parse_value(&pair[1])?);
                if t < prev {
                    return Err(format!("PWL times must not decrease: '{line}'"));
                }
                prev = t;
                points.push((t, v));
            }
            SourceWaveform::Pwl { points }
        }
        other => return Err(format!("unknown WAVE type '{other}'")),
    })
}

/// Parse the trailing `[AC <v> [<phase>]] [WAVE PULSE ... | PULSE ...]` options
/// shared by independent V/I sources. Returns `(ac_mag, ac_phase, wave)`.
///
/// Decision 02:Q-04 (a): both spellings of a transient source are accepted — the
/// bare SPICE one (`V1 in 0 PULSE(0 1 1u …)`) and our own `WAVE` one — because
/// rejecting the common spelling made most ngspice decks unloadable.
fn parse_source_options(
    toks: &[&str],
    mut i: usize,
    line: &str,
    params: &HashMap<String, f64>,
) -> Result<(f64, f64, SourceWaveform), String> {
    let mut ac_mag = 0.0;
    let mut ac_phase = 0.0;
    let mut wave = SourceWaveform::Dc;
    while i < toks.len() {
        let tok = toks[i].to_ascii_uppercase();
        if tok == "AC" && i + 1 < toks.len() {
            ac_mag = parse_value_slot(toks[i + 1], params)?;
            if i + 2 < toks.len() {
                let next = toks[i + 2].to_ascii_uppercase();
                // A numeric token after AC magnitude is the optional phase —
                // unless it opens a waveform, which a bare spelling puts right
                // there (`AC 1 PULSE(0 1 1u)`).
                let numeric = next.parse::<f64>().is_ok()
                    || next.ends_with(|c: char| c.is_ascii_alphabetic());
                if numeric && next != "WAVE" && wave_spec(toks, i + 2).is_none() {
                    ac_phase = parse_value_slot(toks[i + 2], params)?;
                    i += 3;
                } else {
                    i += 2;
                }
            } else {
                i += 2;
            }
        } else if let Some((kind, values, next)) = wave_spec(toks, i) {
            wave = build_wave(&kind, &values, line, params)?;
            i = next;
        } else if tok == "WAVE" && i + 1 < toks.len() {
            let Some((kind, values, next)) = wave_spec(toks, i + 1) else {
                return Err(format!("unknown WAVE type '{}'", toks[i + 1]));
            };
            wave = build_wave(&kind, &values, line, params)?;
            i = next;
        } else {
            // Anything else is a construct the engine does not implement, and it
            // must never be skipped: `V1 in 0 DC 0 PULSE(0 1 1u)` used to parse as
            // a plain 0 V source, so the transient silently became a DC analysis.
            return Err(format!(
                "unsupported source option '{}' in '{}' \
                 (supported: 'AC <mag> [<phase>]' and \
                  'PULSE|SINE|PWL|EXP|SFFM ...' with or without 'WAVE')",
                toks[i], line
            ));
        }
    }
    Ok((ac_mag, ac_phase, wave))
}

/// Load a netlist from disk, resolving `.include`/`.lib` relative to the file
/// and to `search_paths`. Native Micro-Cap `.cir` containers (an INI-like file
/// with a `[Text Area]` holding the SPICE deck) are unwrapped automatically.
pub fn load_file(path: &Path, search_paths: &[PathBuf]) -> Result<Loaded, String> {
    let bytes =
        std::fs::read(path).map_err(|e| format!("cannot read {}: {}", path.display(), e))?;
    // Micro-Cap writes CP1251/CP1252 decks; keep the ASCII netlist intact.
    let text = match String::from_utf8(bytes) {
        Ok(t) => t,
        Err(e) => String::from_utf8_lossy(e.as_bytes()).into_owned(),
    };
    let mut diagnostics = Vec::new();
    let text = strip_bom(&text);
    let text = match microcap_deck(text, &mut diagnostics)? {
        Some(deck) => deck,
        None => text.to_string(),
    };
    // A failed parse must still say *why* it failed: the collected diagnostics
    // are the only place that names the offending model parameter, so they ride
    // along with the error instead of being dropped on the floor.
    load_text_into(&text, path.parent(), search_paths, &mut diagnostics).map_err(|e| {
        if diagnostics.is_empty() {
            e
        } else {
            format!("{e}\n{}", diagnostics.join("\n"))
        }
    })
}

/// `Ok(None)` for a plain SPICE deck; `Ok(Some(deck))` for a native Micro-Cap
/// `.cir` container; an error when the container holds no netlist at all (a
/// schematic-only file — Micro-Cap must export a netlist first).
fn microcap_deck(text: &str, diags: &mut Vec<String>) -> Result<Option<String>, String> {
    let is_container = text.lines().take(12).any(|l| {
        let t = l.trim();
        t.eq_ignore_ascii_case("[Main]") || t.to_ascii_lowercase().starts_with("filetype=cir")
    });
    if !is_container {
        return Ok(None);
    }
    let mut raw: Vec<&str> = Vec::new();
    let mut in_area = false;
    let mut len: Option<usize> = None;
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            in_area = t.eq_ignore_ascii_case("[Text Area]");
            len = None;
            continue;
        }
        if !in_area {
            continue;
        }
        if let Some(v) = t.strip_prefix("Text=").or_else(|| t.strip_prefix("text=")) {
            raw.push(v);
            continue;
        }
        if let Some(v) = t.strip_prefix("Len=").or_else(|| t.strip_prefix("len=")) {
            len = v.trim().parse::<usize>().ok();
            continue;
        }
        if len.is_some_and(|n| n > 0) {
            raw.push(line);
        }
    }
    if raw.is_empty() {
        return Err(format!(
            "native Micro-Cap container without a [Text Area] netlist: export a SPICE netlist from Micro-Cap first ({} component records)",
            text.lines().filter(|l| l.starts_with("[Comp]")).count()
        ));
    }
    // The text area also holds free-text annotations; keep only netlist records
    // and continuation lines, and say how much was dropped.
    let total = raw.len();
    let deck: Vec<&str> = raw
        .into_iter()
        .filter(|l| {
            let t = l.trim();
            let first = t.split_whitespace().next().unwrap_or("");
            t.is_empty()
                || t.starts_with('*')
                || t.starts_with('.')
                || t.starts_with('+')
                || (first.len() > 1
                    && first.starts_with(|c: char| c.is_ascii_alphabetic())
                    && first[1..].starts_with(|c: char| c.is_ascii_digit() || c == '_'))
        })
        .collect();
    let has_element = deck.iter().any(|l| {
        let first = l.trim().split_whitespace().next().unwrap_or("");
        let key = first.to_ascii_lowercase();
        key.starts_with('.')
            || first.starts_with('*')
            || (first.len() > 1
                && first.starts_with(|c: char| c.is_ascii_alphabetic())
                && first[1..].starts_with(|c: char| c.is_ascii_digit() || c == '_'))
    });
    if !has_element {
        return Err("native Micro-Cap container holds no SPICE netlist, only text: export a netlist from Micro-Cap first".into());
    }
    if deck.len() < total {
        diags.push(format!(
            "native Micro-Cap text area: {} of {} lines were text annotations and were skipped",
            total - deck.len(),
            total
        ));
    }
    let mut depth = 0i32;
    let mut elements = 0;
    for l in &deck {
        let t = l.trim();
        let low = t.to_ascii_lowercase();
        if low.starts_with(".subckt") {
            depth += 1;
            continue;
        }
        if low.starts_with(".ends") {
            depth = (depth - 1).max(0);
            continue;
        }
        if depth > 0
            || t.is_empty()
            || t.starts_with('*')
            || t.starts_with('.')
            || t.starts_with('+')
        {
            continue;
        }
        let first = t.split_whitespace().next().unwrap_or("");
        if first.len() > 1
            && first.starts_with(|c: char| c.is_ascii_alphabetic())
            && first[1..].starts_with(|c: char| c.is_ascii_digit() || c == '_')
        {
            elements += 1;
        }
    }
    if elements == 0 {
        diags.push(format!(
            "native Micro-Cap container: the text area holds {} definition lines and no circuit; the schematic itself lives in the graphical [Comp]/[Wire] sections, which are not imported yet",
            deck.len()
        ));
    }
    Ok(Some(deck.join("\n") + "\n"))
}

/// Flatten netlist text: resolve includes, join `+` continuations, expand
/// subcircuits and substitute parameters, then parse.
pub fn load_text(
    text: &str,
    base_dir: Option<&Path>,
    search_paths: &[PathBuf],
) -> Result<Loaded, String> {
    let mut diagnostics = Vec::new();
    load_text_into(text, base_dir, search_paths, &mut diagnostics)
}

fn load_text_into(
    text: &str,
    base_dir: Option<&Path>,
    search_paths: &[PathBuf],
    diagnostics: &mut Vec<String>,
) -> Result<Loaded, String> {
    let mut stack: Vec<PathBuf> = Vec::new();
    let mut done: Vec<(PathBuf, Option<String>)> = Vec::new();
    let text = strip_bom(text);
    let included = read_includes(
        text,
        base_dir,
        search_paths,
        diagnostics,
        &mut stack,
        &mut done,
    )?;
    let joined = join_continuations(&included);
    // `.param` names are checked here, before expansion: inside a subcircuit body
    // a name has a scope, and after expansion two instances of one body would each
    // contribute their own copy of the same `.param` line.
    report_duplicate_params(&joined, diagnostics);
    let flat = expand_subcircuits(&joined, diagnostics)?;
    warn_param_name_shadowing_a_net(&flat, diagnostics);
    warn_param_name_shadowing_a_model(&flat, diagnostics);
    let flat = substitute_global_params(&flat);
    let schematic = parse_flat(&flat, diagnostics)?;
    Ok(Loaded {
        schematic,
        text: flat,
        deck: joined,
        diagnostics: std::mem::take(diagnostics),
    })
}

/// Write a loaded deck back out as a deck.
///
/// `to_netlist` serializes the *schematic* — components and model cards, no
/// analyses — so `--netlist-out` used to emit a file with not one `.tran`,
/// `.op` or `.meas` in it, which ngspice refuses and a reader cannot check
/// against the original (backlog-02 O-08). This keeps every directive and the
/// `.subckt` structure, so the result loads back to the very same circuit.
pub fn to_deck(loaded: &Loaded) -> String {
    let mut out = loaded.deck.clone();
    if !out.trim().is_empty() && !out.lines().any(|l| l.trim().eq_ignore_ascii_case(".end")) {
        out.push_str(".end\n");
    }
    out
}

fn unquote(tok: &str) -> &str {
    tok.trim_matches(|c| c == '"' || c == '\'')
}

/// Join SPICE `+` continuation lines onto the previous line.
fn join_continuations(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        let t = line.split(';').next().unwrap_or("").trim();
        if let Some(rest) = t.strip_prefix('+') {
            if !out.is_empty() {
                out.push(' ');
                out.push_str(rest.trim());
            }
            continue;
        }
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(t);
    }
    out.push('\n');
    out
}

fn resolve_include(file: &str, base: Option<&Path>, search: &[PathBuf]) -> Result<PathBuf, String> {
    let p = Path::new(file);
    let mut cands: Vec<PathBuf> = Vec::new();
    if p.is_absolute() {
        cands.push(p.to_path_buf());
    } else {
        if let Some(b) = base {
            cands.push(b.join(p));
        }
        for d in search {
            cands.push(d.join(p));
        }
        cands.push(p.to_path_buf());
    }
    let mut tried = Vec::new();
    for c in &cands {
        if c.is_file() {
            return Ok(c.clone());
        }
        tried.push(c.display().to_string());
    }
    Err(format!(
        "include not found: '{}' (tried: {})",
        file,
        tried.join(", ")
    ))
}

/// Take the `.lib <entry>` section of a library file, or the whole file when it
/// has no sections (plain model files like `2N2222.lib`).
fn pick_lib_section(text: &str, entry: &str, path: &Path) -> Result<String, String> {
    let entries: Vec<String> = text
        .lines()
        .filter_map(|l| {
            let mut it = l.split_whitespace();
            match (it.next(), it.next()) {
                (Some(h), Some(e)) if h.eq_ignore_ascii_case(".lib") => {
                    Some(e.to_ascii_lowercase())
                }
                _ => None,
            }
        })
        .collect();
    if entries.is_empty() {
        return Ok(text.to_string());
    }
    let mut out = String::new();
    let mut inside = false;
    for line in text.lines() {
        let mut it = line.split_whitespace();
        let head = it.next().unwrap_or("");
        if !inside {
            if head.eq_ignore_ascii_case(".lib")
                && it.next().is_some_and(|e| e.eq_ignore_ascii_case(entry))
            {
                inside = true;
            }
            continue;
        }
        if head.eq_ignore_ascii_case(".endl") || head.eq_ignore_ascii_case(".eom") {
            inside = false;
            continue;
        }
        out.push_str(line.trim());
        out.push('\n');
    }
    if !out.trim().is_empty() {
        return Ok(out);
    }
    let names: Vec<&str> = entries.iter().take(12).map(String::as_str).collect();
    Err(format!(
        "library entry '{}' not found in {} (available: {})",
        entry,
        path.display(),
        names.join(", ")
    ))
}

fn read_dep(
    file: &str,
    entry: Option<&str>,
    base: Option<&Path>,
    search: &[PathBuf],
    diags: &mut Vec<String>,
    stack: &mut Vec<PathBuf>,
    done: &mut Vec<(PathBuf, Option<String>)>,
) -> Result<String, String> {
    let path = resolve_include(file, base, search)?;
    let canon = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
    if stack.contains(&canon) {
        return Err(format!("include cycle through '{}'", path.display()));
    }
    let key = (canon.clone(), entry.map(str::to_ascii_lowercase));
    if done.contains(&key) {
        diags.push(format!(
            "'{}' was already included; the second copy was skipped",
            file
        ));
        return Ok(String::new());
    }
    let bytes =
        std::fs::read(&path).map_err(|e| format!("cannot read {}: {}", path.display(), e))?;
    let content = match String::from_utf8(bytes) {
        Ok(t) => t,
        Err(e) => String::from_utf8_lossy(e.as_bytes()).into_owned(),
    };
    let content = match entry {
        Some(e) => pick_lib_section(&content, e, &path)?,
        None => content,
    };
    stack.push(canon);
    let out = read_includes(&content, path.parent(), search, diags, stack, done)?;
    stack.pop();
    done.push(key);
    Ok(out)
}

/// Recursively inline `.include file`, `.inc file` and `.lib file [entry]`.
fn read_includes(
    text: &str,
    base: Option<&Path>,
    search: &[PathBuf],
    diags: &mut Vec<String>,
    stack: &mut Vec<PathBuf>,
    done: &mut Vec<(PathBuf, Option<String>)>,
) -> Result<String, String> {
    if stack.len() >= 64 {
        return Err("include nesting deeper than 64 levels".into());
    }
    let mut out = String::with_capacity(text.len());
    let has_sections = text.lines().any(|l| {
        let h = l.split_whitespace().next().unwrap_or("");
        h.eq_ignore_ascii_case(".endl") || h.eq_ignore_ascii_case(".eom")
    });
    for raw in text.lines() {
        let line = raw.trim();
        let mut it = line.split_whitespace();
        let head = it.next().unwrap_or("");
        let args: Vec<&str> = it.map(unquote).collect();
        if head.eq_ignore_ascii_case(".include") || head.eq_ignore_ascii_case(".inc") {
            let Some(file) = args.first() else {
                return Err(format!(".include without a file: '{}'", line));
            };
            out.push_str(&read_dep(file, None, base, search, diags, stack, done)?);
        } else if head.eq_ignore_ascii_case(".lib") {
            let Some(file) = args.first() else {
                return Err(format!(".lib without a file: '{}'", line));
            };
            if let Err(e) = resolve_include(file, base, search) {
                // A `.lib <entry>` header inside a library file that was included
                // wholesale: skip it (and its section) instead of looking for a
                // file named `<entry>`.
                if args.len() == 1 && has_sections {
                    continue;
                }
                return Err(e);
            }
            match args.as_slice() {
                [] => unreachable!("checked above"),
                [f] => out.push_str(&read_dep(f, None, base, search, diags, stack, done)?),
                [f, entry, ..] => {
                    out.push_str(&read_dep(f, Some(entry), base, search, diags, stack, done)?)
                }
            }
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    Ok(out)
}

/// A `.subckt` definition: formal pins, parameter defaults and body lines.
fn canonicalize_globals(line: &str, globals: &HashMap<String, String>) -> String {
    if !line
        .split_whitespace()
        .any(|t| globals.contains_key(&t.to_ascii_lowercase()))
    {
        return line.to_string();
    }
    let mut out = line.to_string();
    for (lower, canon) in globals {
        if lower != canon {
            out = out
                .split(' ')
                .map(|t| {
                    if t.eq_ignore_ascii_case(lower) {
                        canon.as_str()
                    } else {
                        t
                    }
                })
                .collect::<Vec<_>>()
                .join(" ");
        }
    }
    out
}

struct Subckt {
    pins: Vec<String>,
    params: HashMap<String, String>,
    body: Vec<String>,
    /// Names a `.param` inside the body declares. SPICE scopes those to the
    /// subcircuit; the loader collects `.param` from the whole flattened deck, so
    /// they leak — the pair is what `warn_subckt_params_leak` reports.
    body_params: Vec<String>,
}

/// Report every `.param` declared inside a `.subckt` body and not shadowed by a
/// formal parameter of the same name: the loader applies it to the whole deck,
/// while SPICE would scope it to the subcircuit (decision 02:Q-03 variant b —
/// deck-wide behaviour plus a warning, so nothing changes silently).
fn warn_subckt_params_leak(defs: &HashMap<String, Subckt>, diags: &mut Vec<String>) {
    let mut leaking: Vec<String> = Vec::new();
    for (name, sub) in defs {
        for p in &sub.body_params {
            if sub.params.contains_key(p) {
                continue;
            }
            leaking.push(format!("'.param {p}' in subcircuit '{name}'"));
        }
    }
    if leaking.is_empty() {
        return;
    }
    leaking.sort();
    leaking.dedup();
    diags.push(format!(
        "{}: declared inside a subcircuit; SPICE scopes it there, schemkit applies it deck-wide",
        leaking.join(", ")
    ));
}

fn collect_subckts(
    lines: &[String],
    diags: &mut Vec<String>,
) -> Result<HashMap<String, Subckt>, String> {
    let mut defs: HashMap<String, Subckt> = HashMap::new();
    collect_subckts_into(lines, &mut defs, diags, 0)?;
    Ok(defs)
}

fn collect_subckts_into(
    lines: &[String],
    defs: &mut HashMap<String, Subckt>,
    diags: &mut Vec<String>,
    depth: usize,
) -> Result<(), String> {
    if depth > 8 {
        return Err("subcircuit definitions nested deeper than 8 levels".into());
    }
    let mut i = 0;
    let mut nested: Vec<Vec<String>> = Vec::new();
    while i < lines.len() {
        let toks: Vec<&str> = lines[i].split_whitespace().collect();
        if !toks
            .first()
            .is_some_and(|t| t.eq_ignore_ascii_case(".subckt"))
        {
            i += 1;
            continue;
        }
        if toks.len() < 2 {
            return Err(format!(".subckt without a name: '{}'", lines[i]));
        }
        let name = toks[1].to_ascii_lowercase();
        let (pins, params) = split_pins_params(&toks[2..]);
        let mut body = Vec::new();
        let mut level = 0usize;
        let mut j = i + 1;
        let mut closed = false;
        while j < lines.len() {
            let h = lines[j].split_whitespace().next().unwrap_or("");
            if h.eq_ignore_ascii_case(".subckt") {
                level += 1;
            } else if h.eq_ignore_ascii_case(".ends") || h.eq_ignore_ascii_case(".eom") {
                if level == 0 {
                    closed = true;
                    break;
                }
                level -= 1;
            }
            body.push(lines[j].clone());
            j += 1;
        }
        if !closed {
            return Err(format!("unterminated .subckt '{}'", name));
        }
        if defs
            .insert(
                name.clone(),
                Subckt {
                    pins,
                    params,
                    body: body.clone(),
                    body_params: collect_param_strings(&body.join("\n"))
                        .into_keys()
                        .collect(),
                },
            )
            .is_some()
        {
            diags.push(format!(
                "subcircuit '{}' is defined more than once; the last definition wins",
                name
            ));
        }
        if body.iter().any(|l| {
            l.split_whitespace()
                .next()
                .is_some_and(|t| t.eq_ignore_ascii_case(".subckt"))
        }) {
            nested.push(body);
        }
        i = j + 1;
    }
    for body in nested {
        collect_subckts_into(&body, defs, diags, depth + 1)?;
    }
    Ok(())
}

/// Byte spans of whitespace-delimited tokens.
fn token_spans(line: &str) -> Vec<(usize, usize)> {
    let b = line.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i].is_ascii_whitespace() {
            i += 1;
            continue;
        }
        let start = i;
        while i < b.len() && !b[i].is_ascii_whitespace() {
            i += 1;
        }
        out.push((start, i));
    }
    out
}

fn apply_edits(text: &str, mut edits: Vec<(usize, usize, String)>) -> String {
    if edits.is_empty() {
        return text.to_string();
    }
    edits.sort_by_key(|(a, _, _)| *a);
    let mut out = String::with_capacity(text.len());
    let mut pos = 0;
    for (a, b, r) in edits {
        if a < pos {
            continue;
        }
        out.push_str(&text[pos..a]);
        out.push_str(&r);
        pos = b;
    }
    out.push_str(&text[pos..]);
    out
}

/// Replace parameter names (standalone token or `KEY=NAME`) with their values.
///
/// The element name and every net position in `protected` are never
/// substituted: a deck may name a net `rl` and also declare `.param rl=1k`, and
/// renaming the net to the value silently shorts two nets that were separate.
/// Every other position (the element value, an inline `K=` parameter, a
/// `.model` argument) keeps the substitution.
fn subst_params(text: &str, params: &HashMap<String, String>, protected: &[usize]) -> String {
    if params.is_empty() {
        return text.to_string();
    }
    let mut edits = Vec::new();
    for (i, (a, b)) in token_spans(text).into_iter().enumerate() {
        if i == 0 || protected.contains(&i) {
            continue;
        }
        let tok = &text[a..b];
        let repl = match tok.split_once('=') {
            // `KEY=NAME` refers to a parameter *by name in the value slot*, so
            // the lookup is on the value. Looking the key up instead silently
            // rewrote an explicit `W=1u` whenever a parameter happened to be
            // called `W`, and never resolved `W=wf`.
            Some((k, v)) => params
                .get(&v.to_ascii_lowercase())
                .map(|p| format!("{k}={p}")),
            None => params.get(&tok.to_ascii_lowercase()).cloned(),
        };
        if let Some(r) = repl {
            edits.push((a, b, r));
        }
    }
    apply_edits(text, edits)
}

/// Token indices of an element line that must survive `.param` substitution:
/// the name (index 0), every net position, and the card name of a `.model` line.
///
/// The `.model` name is a *reference*: `D1 a 0 DM` points at `.model DM …`, and
/// substituting it rewrote both sides consistently, so nothing complained while
/// the deck stopped saying what it says (backlog-02 O-15).
fn param_protected_indices(
    head: &str,
    toks: &[&str],
    defs: &HashMap<String, Subckt>,
    models: &HashSet<String>,
) -> Vec<usize> {
    let mut idx = vec![0usize];
    if head.eq_ignore_ascii_case(".model") {
        idx.push(1);
    }
    idx.extend(node_token_indices(head, toks, defs));
    idx.extend(model_token_index(head, toks, models));
    idx
}

/// `.param k=v` values as text, tolerating `k = v` and multiple pairs per line.
fn collect_param_strings(text: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for raw in text.lines() {
        let line = raw.trim();
        if !line.to_ascii_lowercase().starts_with(".param") {
            continue;
        }
        let toks: Vec<&str> = line.split_whitespace().skip(1).collect();
        for (k, v) in split_pins_params(&toks).1 {
            out.insert(k, v);
        }
    }
    out
}

/// Substitute global `.param` values into element lines (directives keep their
/// own text so that expressions are left for the expression engine).
fn substitute_global_params(text: &str) -> String {
    let params = collect_param_strings(text);
    if params.is_empty() {
        return text.to_string();
    }
    let models = model_names(text);
    text.lines()
        .map(|l| {
            let trimmed = l.trim_start();
            if trimmed.to_ascii_lowercase().starts_with(".param") {
                return l.to_string();
            }
            let toks: Vec<&str> = l.split_whitespace().collect();
            let protected = param_protected_indices(
                toks.first().copied().unwrap_or(""),
                &toks,
                &HashMap::new(),
                &models,
            );
            subst_params(l, &params, &protected)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// A `.param` whose name is also a net name is legal SPICE but ambiguous here:
/// the net position wins, so the parameter can never be referenced from that
/// net. Say so instead of leaving the reader to find out why `rl` did nothing.
fn warn_param_name_shadowing_a_net(text: &str, diagnostics: &mut Vec<String>) {
    let params = collect_param_strings(text);
    if params.is_empty() {
        return;
    }
    let models = model_names(text);
    let mut clashes: Vec<String> = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('*') || line.starts_with('.') {
            continue;
        }
        let toks: Vec<&str> = line.split_whitespace().collect();
        for i in param_protected_indices(
            toks.first().copied().unwrap_or(""),
            &toks,
            &HashMap::new(),
            &models,
        ) {
            let Some(tok) = toks.get(i) else { continue };
            if params.contains_key(&tok.to_ascii_lowercase())
                && !clashes.iter().any(|c| c.eq_ignore_ascii_case(tok))
            {
                clashes.push((*tok).to_string());
            }
        }
    }
    if clashes.is_empty() {
        return;
    }
    clashes.sort();
    diagnostics.push(format!(
        ".param name is also a net name, so the net wins and the parameter is \
         unreachable from it: {}",
        clashes.join(", ")
    ));
}

/// A `.param` that happens to be called like a `.model` card is legal SPICE and
/// silently useless here: the card name is a reference, not a value, so the
/// parameter never reaches it. Saying so is the difference between a deck that
/// looks like it tunes `IS` and one that does (backlog-02 O-15).
fn warn_param_name_shadowing_a_model(text: &str, diagnostics: &mut Vec<String>) {
    let params = collect_param_strings(text);
    if params.is_empty() {
        return;
    }
    let mut clashes: Vec<String> = model_names(text)
        .into_iter()
        .filter(|m| params.contains_key(m))
        .collect();
    if clashes.is_empty() {
        return;
    }
    clashes.sort();
    diagnostics.push(format!(
        ".param name is also a .model card name, so the card wins and the parameter is \
         unreachable from it: {}",
        clashes.join(", ")
    ));
}

/// Split a token list into node names and `key = value` parameters, accepting
/// `k=v`, `k = v`, `k =v` and `k= v` (keys lower-cased).
fn split_pins_params(toks: &[&str]) -> (Vec<String>, HashMap<String, String>) {
    let mut pins = Vec::new();
    let mut params: HashMap<String, String> = HashMap::new();
    let mut params_only = false;
    let mut i = 0;
    while i < toks.len() {
        let t = toks[i];
        if t.eq_ignore_ascii_case("params") || t.eq_ignore_ascii_case("params:") {
            params_only = true;
            i += 1;
            continue;
        }
        if let Some(next) = toks.get(i + 1) {
            if *next == "=" {
                if let Some(v) = toks.get(i + 2) {
                    params.insert(t.to_ascii_lowercase(), (*v).to_string());
                    i += 3;
                    continue;
                }
            } else if let Some(v) = next.strip_prefix('=') {
                if !v.is_empty() {
                    params.insert(t.to_ascii_lowercase(), v.to_string());
                    i += 2;
                    continue;
                }
            }
        }
        if let Some((k, v)) = t.split_once('=') {
            if !k.is_empty() {
                let v = v.trim_matches(|c: char| c == '(' || c == ')');
                let v = if v.is_empty() {
                    toks.get(i + 1).copied().unwrap_or("")
                } else {
                    v
                };
                params.insert(k.to_ascii_lowercase(), v.to_string());
                i += if v.is_empty() { 2 } else { 1 };
                continue;
            }
        }
        if !params_only {
            pins.push(t.to_ascii_lowercase());
        }
        i += 1;
    }
    (pins, params)
}

/// Index of the MOSFET model token in `M<name> d g s [b] <model> [k=v ...]`.
///
/// The model is the *last* token that is not a `key=value` parameter, so both
/// the three-terminal (`M1 d g s model`) and the four-terminal
/// (`M1 d g s b model`) spelling are found without consulting the card list.
fn mosfet_model_index(toks: &[&str]) -> Option<usize> {
    (4..toks.len()).rev().find(|&i| !toks[i].contains('='))
}

fn is_element(head: &str) -> bool {
    head.starts_with(|c: char| c.is_ascii_alphabetic()) && !head.starts_with('.')
}

/// Names every `.model` card in `text` declares. A card name is a *reference* the
/// element lines carry, so the substitution pass has to know which tokens are
/// references and which are values (backlog-02 O-15).
fn model_names(text: &str) -> HashSet<String> {
    text.lines()
        .filter_map(|raw| {
            let line = raw.trim();
            if !line.to_ascii_lowercase().starts_with(".model") {
                return None;
            }
            line.split_whitespace()
                .nth(1)
                .map(|n| n.to_ascii_lowercase())
        })
        .collect()
}

/// Token indices that hold net names for an element line.
fn node_token_indices(head: &str, toks: &[&str], defs: &HashMap<String, Subckt>) -> Vec<usize> {
    let k = head.chars().next().unwrap_or(' ');
    let mut idx: Vec<usize> = match k.to_ascii_uppercase() {
        'R' | 'C' | 'L' | 'V' | 'I' | 'D' | 'B' | 'F' | 'H' => (1..3).collect(),
        'Q' => (1..4).collect(),
        'E' | 'G' => (1..5).collect(),
        // `M<name> d g s [b] <model> [k=v ...]`: the bulk is optional, so the
        // model token must be found rather than assumed to sit at index 4.
        // Assuming it rewrote the model *name* as if it were a net.
        'M' => match mosfet_model_index(toks) {
            Some(model) => (1..model).collect(),
            None => Vec::new(),
        },
        'X' => match (1..toks.len())
            .rev()
            .find(|&i| !toks[i].contains('=') && defs.contains_key(&toks[i].to_ascii_lowercase()))
        {
            Some(end) => (1..end).collect(),
            None => Vec::new(),
        },
        _ => Vec::new(),
    };
    idx.truncate(toks.len().saturating_sub(1));
    idx
}

/// Token index of the `.model` card an element line references, if any.
///
/// A card name is a *reference*, not a value. Substituting it rewrote the `.model`
/// line and every device pointing at it, consistently — so nothing complained
/// while the deck stopped saying what it says (`D1 a 0 DM` became `D1 a 0 5`;
/// `M1 d g s NM` became a reference to a card called `5`, which then failed to
/// resolve at all). Backlog-02 O-15.
fn model_token_index(head: &str, toks: &[&str], models: &HashSet<String>) -> Option<usize> {
    match head.chars().next()?.to_ascii_uppercase() {
        // `D<name> n+ n- [model] [IS= …]`: the first trailing token that is not a
        // `k=v` pair.
        'D' => (3..toks.len()).find(|&i| !toks[i].contains('=')),
        'M' => mosfet_model_index(toks),
        // `Q<name> c b e [s] <model>`: whichever trailing token names a card the
        // deck declares.
        'Q' => (4..toks.len()).find(|&i| models.contains(&toks[i].to_ascii_lowercase())),
        _ => None,
    }
}

/// Per-instance rewriting context for one subcircuit body.
struct Inst<'a> {
    inst: &'a str,
    defs: &'a HashMap<String, Subckt>,
    node_map: HashMap<String, String>,
    names: HashMap<String, String>,
    models: HashSet<String>,
    params: HashMap<String, String>,
}

/// Net names referenced as `V(a)` / `V(a,b)` inside a value or expression.
fn expression_nets(line: &str) -> Vec<String> {
    let b = line.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < line.len() {
        let is_id =
            i > 0 && (b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_' || b[i - 1] == b'.');
        if !is_id && (b[i] == b'V' || b[i] == b'v') && b.get(i + 1) == Some(&b'(') {
            if let Some(rel) = line[i + 2..].find(')') {
                let close = i + 2 + rel;
                for arg in line[i + 2..close].split(',') {
                    let a = arg.trim();
                    if !a.is_empty() && a != "0" {
                        out.push(a.to_ascii_lowercase());
                    }
                }
                i = close + 1;
                continue;
            }
        }
        i += 1;
    }
    out
}

fn rewrite_refs(text: &str, ctx: &Inst) -> String {
    let b = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < text.len() {
        let c = b[i];
        let is_id =
            i > 0 && (b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_' || b[i - 1] == b'.');
        if !is_id
            && (c == b'V' || c == b'v' || c == b'I' || c == b'i')
            && b.get(i + 1) == Some(&b'(')
        {
            if let Some(rel) = text[i + 2..].find(')') {
                let close = i + 2 + rel;
                let inner = &text[i + 2..close];
                if c == b'I' || c == b'i' {
                    if let Some(real) = ctx.names.get(&inner.trim().to_ascii_lowercase()) {
                        out.push_str(&format!("I({}__{})", real, ctx.inst));
                        i = close + 1;
                        continue;
                    }
                } else {
                    let mapped: Vec<String> = inner
                        .split(',')
                        .map(|a| {
                            let a = a.trim();
                            ctx.node_map
                                .get(&a.to_ascii_lowercase())
                                .cloned()
                                .unwrap_or_else(|| a.to_string())
                        })
                        .collect();
                    out.push_str(&format!("V({})", mapped.join(",")));
                    i = close + 1;
                    continue;
                }
            }
        }
        let len = text[i..].chars().next().map_or(1, char::len_utf8);
        out.push_str(&text[i..i + len]);
        i += len;
    }
    out
}

fn rewrite_body_line(line: &str, ctx: &Inst) -> String {
    let spans = token_spans(line);
    if spans.is_empty() {
        return String::new();
    }
    let toks: Vec<&str> = spans.iter().map(|(a, b)| &line[*a..*b]).collect();
    let head = toks[0];
    let kind = head.chars().next().unwrap_or(' ').to_ascii_uppercase();
    let mut edits: Vec<(usize, usize, String)> = Vec::new();

    let mut rewritten: Vec<usize> = vec![0];
    if is_element(head) {
        edits.push((spans[0].0, spans[0].1, format!("{}__{}", head, ctx.inst)));
    }
    for i in node_token_indices(head, &toks, ctx.defs) {
        let tok = toks[i];
        let net = ctx
            .node_map
            .get(&tok.to_ascii_lowercase())
            .cloned()
            .unwrap_or_else(|| tok.to_string());
        edits.push((spans[i].0, spans[i].1, net));
        rewritten.push(i);
    }
    if matches!(kind, 'F' | 'H') && toks.len() > 3 {
        let sense = toks[3];
        if ctx.names.contains_key(&sense.to_ascii_lowercase()) {
            edits.push((spans[3].0, spans[3].1, format!("{}__{}", sense, ctx.inst)));
            rewritten.push(3);
        }
    }
    let model_idx = match kind {
        // The substrate node of a 4-terminal `Q` shifts the model by one; ask
        // the card list which token actually names a model this body defines.
        'Q' => [4usize, 5].into_iter().find(|&i| {
            ctx.models
                .contains(&toks.get(i).unwrap_or(&"").to_ascii_lowercase())
        }),
        'M' => mosfet_model_index(&toks)
            .filter(|&i| ctx.models.contains(&toks[i].to_ascii_lowercase())),
        'D' => (3..toks.len()).find(|&i| {
            !toks[i].contains('=') && ctx.models.contains(&toks[i].to_ascii_lowercase())
        }),
        _ => None,
    };
    // Every candidate above already tested membership in `ctx.models`, so the
    // extra check here would be the same one twice.
    if let Some(i) = model_idx {
        edits.push((spans[i].0, spans[i].1, format!("{}__{}", toks[i], ctx.inst)));
        rewritten.push(i);
    }
    if head.eq_ignore_ascii_case(".model") && toks.len() > 1 {
        edits.push((spans[1].0, spans[1].1, format!("{}__{}", toks[1], ctx.inst)));
        rewritten.push(1);
    }

    let joined = apply_edits(line, edits);
    // A position already rewritten into the instance scope must not be replaced
    // a second time by a subckt formal that happens to share its name.
    let mut protected = param_protected_indices(head, &toks, ctx.defs, &ctx.models);
    protected.extend(rewritten);
    protected.retain(|i| *i < toks.len());
    protected.sort_unstable();
    protected.dedup();
    let with_params = subst_params(&joined, &ctx.params, &protected);
    rewrite_refs(&with_params, ctx)
}

fn expand_instance(
    line: &str,
    defs: &HashMap<String, Subckt>,
    stack: &mut Vec<String>,
    diags: &mut Vec<String>,
    out: &mut Vec<String>,
    globals: &HashMap<String, String>,
    reserved: &HashSet<String>,
) -> Result<(), String> {
    let spans = token_spans(line);
    let toks: Vec<&str> = spans.iter().map(|(a, b)| &line[*a..*b]).collect();
    if toks.len() < 2 {
        return Err(format!("malformed subcircuit call: '{}'", line));
    }
    let inst = toks[0];
    let name_idx = (1..toks.len())
        .rev()
        .find(|&i| !toks[i].contains('=') && defs.contains_key(&toks[i].to_ascii_lowercase()));
    let Some(idx) = name_idx else {
        let known: Vec<&str> = defs.keys().take(8).map(String::as_str).collect();
        return Err(format!(
            "unknown subcircuit in '{}' (defined: {})",
            line,
            known.join(", ")
        ));
    };
    let key = toks[idx].to_ascii_lowercase();
    let sub = &defs[&key];
    if stack.contains(&key) {
        return Err(format!(
            "recursive subcircuit '{}' (cycle: {} -> {})",
            key,
            stack.join(" -> "),
            key
        ));
    }
    if stack.len() >= 64 {
        return Err("subcircuits nested deeper than 64 levels".into());
    }
    let nodes = &toks[1..idx];
    if nodes.len() > sub.pins.len() {
        return Err(format!(
            "{}: '{}' declares {} pins but {} nodes were given",
            inst,
            key,
            sub.pins.len(),
            nodes.len()
        ));
    }

    let (_, mut params) = split_pins_params(&toks[idx + 1..]);
    // SPICE refuses an instance parameter the `.subckt` does not declare, and so
    // must we: `entry().or_insert()` used to drop it in silence, so a deck with a
    // typo'd gain was simulated with the body default (backlog-02 O-05).
    let unknown: Vec<&String> = params
        .keys()
        .filter(|k| !sub.params.contains_key(*k))
        .collect();
    if !unknown.is_empty() {
        let mut names: Vec<&str> = unknown.iter().map(|k| k.as_str()).collect();
        names.sort_unstable();
        let mut known: Vec<&str> = sub.params.keys().map(String::as_str).collect();
        known.sort_unstable();
        return Err(format!(
            "{inst}: unknown parameter{} {} for subcircuit '{}' \
             (declared there: {})",
            if names.len() == 1 { "" } else { "s" },
            names.join(", "),
            key,
            if known.is_empty() {
                "none".to_string()
            } else {
                known.join(", ")
            }
        ));
    }
    for (k, v) in sub.params.clone() {
        params.entry(k).or_insert(v);
    }

    let mut node_map: HashMap<String, String> = HashMap::new();
    for (i, pin) in sub.pins.iter().enumerate() {
        match nodes.get(i) {
            Some(n) => {
                node_map.insert(pin.clone(), (*n).to_string());
            }
            None => {
                node_map.insert(pin.clone(), format!("{inst}__nc{i}"));
                diags.push(format!(
                    "{}: pin '{}' of '{}' is left unconnected",
                    inst, pin, key
                ));
            }
        }
    }

    let mut names: HashMap<String, String> = HashMap::new();
    let mut models: HashSet<String> = HashSet::new();
    for l in &sub.body {
        let t: Vec<&str> = l.split_whitespace().collect();
        let Some(head) = t.first() else { continue };
        if head.eq_ignore_ascii_case(".model") {
            if let Some(name) = t.get(1) {
                models.insert((*name).to_ascii_lowercase());
            }
        } else if is_element(head) {
            names.insert(head.to_ascii_lowercase(), (*head).to_string());
        }
    }
    for l in &sub.body {
        let t: Vec<&str> = l.split_whitespace().collect();
        let Some(head) = t.first() else { continue };
        for i in node_token_indices(head, &t, defs) {
            let Some(tok) = t.get(i) else { continue };
            let key = tok.to_ascii_lowercase();
            if *tok == "0" {
                continue;
            }
            if let Some(canon) = globals.get(&key) {
                node_map.insert(key.clone(), canon.clone());
                continue;
            }
            let generated = format!("{inst}__{tok}");
            if reserved.contains(&generated.to_ascii_lowercase()) {
                return Err(format!(
                    "generated net name '{}' for instance '{}' collides with an existing net; rename that net in the deck",
                    generated, inst
                ));
            }
            node_map.entry(key).or_insert_with(|| generated);
        }
        // Nets that only appear inside V(...) still belong to this instance.
        for key in expression_nets(l) {
            if let Some(canon) = globals.get(&key) {
                node_map.insert(key.clone(), canon.clone());
            } else {
                let generated = format!("{inst}__{key}");
                if reserved.contains(&generated.to_ascii_lowercase()) {
                    return Err(format!(
                        "generated net name '{}' for instance '{}' collides with an existing net; rename that net in the deck",
                        generated, inst
                    ));
                }
                node_map.entry(key.clone()).or_insert_with(|| generated);
            }
        }
    }

    let ctx = Inst {
        inst,
        defs,
        node_map,
        names,
        models,
        params,
    };
    stack.push(key);
    let res = expand_lines(
        &sub.body,
        defs,
        stack,
        diags,
        out,
        Some(&ctx),
        globals,
        reserved,
    );
    stack.pop();
    res
}

fn expand_subcircuits(text: &str, diags: &mut Vec<String>) -> Result<String, String> {
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let mut defs = collect_subckts(&lines, diags)?;
    // `.global` names are visible from every hierarchy level; keep the spelling
    // the deck uses so `V(vdd)` inside a body and `VDD` at the top level are the
    // same net (SPICE names are case-insensitive, `net_index` is not).
    let mut globals: HashMap<String, String> = HashMap::new();
    for l in &lines {
        let mut it = l.split_whitespace();
        if it.next().is_some_and(|h| h.eq_ignore_ascii_case(".global")) {
            for n in it {
                globals
                    .entry(n.to_ascii_lowercase())
                    .or_insert_with(|| (*n).to_string());
            }
        }
    }
    // Names already used by top-level nets: a generated per-instance name must
    // never collide with them, or two different nets would be silently shorted.
    let mut reserved: HashSet<String> = HashSet::new();
    for l in &lines {
        let head = l.split_whitespace().next().unwrap_or("");
        if head.starts_with('.') {
            continue;
        }
        for tok in l.split_whitespace() {
            reserved.insert(tok.to_ascii_lowercase());
        }
    }
    if !globals.is_empty() {
        lines = lines
            .iter()
            .map(|l| canonicalize_globals(l, &globals))
            .collect();
        defs = collect_subckts(&lines, diags)?;
    }
    warn_subckt_params_leak(&defs, diags);
    let mut out: Vec<String> = Vec::new();
    let mut stack: Vec<String> = Vec::new();
    expand_lines(
        &lines, &defs, &mut stack, diags, &mut out, None, &globals, &reserved,
    )?;
    let mut flat = out.join("\n");
    flat.push('\n');
    Ok(flat)
}

/// Emit lines, expanding `X` calls. `ctx` is `Some` inside a subcircuit body,
/// where element lines are rewritten into the instance scope.
fn expand_lines(
    lines: &[String],
    defs: &HashMap<String, Subckt>,
    stack: &mut Vec<String>,
    diags: &mut Vec<String>,
    out: &mut Vec<String>,
    ctx: Option<&Inst>,
    globals: &HashMap<String, String>,
    reserved: &HashSet<String>,
) -> Result<(), String> {
    let mut i = 0;
    while i < lines.len() {
        if out.len() > 200_000 {
            return Err("subcircuit expansion produced more than 200000 lines".into());
        }
        let head = lines[i].split_whitespace().next().unwrap_or("");
        if head.eq_ignore_ascii_case(".end") || head.eq_ignore_ascii_case(".endc") {
            break;
        }
        if head.eq_ignore_ascii_case(".subckt") {
            let mut level = 0i32;
            while i < lines.len() {
                let h = lines[i].split_whitespace().next().unwrap_or("");
                if h.eq_ignore_ascii_case(".subckt") {
                    level += 1;
                } else if h.eq_ignore_ascii_case(".ends") || h.eq_ignore_ascii_case(".eom") {
                    level -= 1;
                    if level == 0 {
                        break;
                    }
                }
                i += 1;
            }
            if level != 0 {
                return Err("unterminated .subckt block".into());
            }
            i += 1;
            continue;
        }
        if head.starts_with(|c: char| c == 'X' || c == 'x') {
            let call = match ctx {
                Some(ctx) => rewrite_body_line(&lines[i], ctx),
                None => lines[i].clone(),
            };
            expand_instance(&call, defs, stack, diags, out, globals, reserved)?;
            i += 1;
            continue;
        }
        match ctx {
            Some(ctx) => out.push(rewrite_body_line(&lines[i], ctx)),
            None => out.push(lines[i].clone()),
        }
        i += 1;
    }
    Ok(())
}

/// Index of the token that carries the `E`/`G` keyword `kw` (`VALUE`, `POLY`,
/// `PWL`, ...), or `None`. Only a token that *starts* with the keyword and then
/// carries `(`, `=` or `{` counts, so a net called `outvalue`, `polynet` or
/// `table1` stays a net.
fn source_keyword(toks: &[&str], kw: &str) -> Option<usize> {
    toks.iter().enumerate().position(|(i, t)| {
        let t = t.trim();
        if t.get(..kw.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(kw))
            && t[kw.len()..]
                .chars()
                .next()
                .is_some_and(|c| matches!(c, '(' | '=' | '{'))
        {
            return true;
        }
        // `VALUE = expr` / `TABLE {...}`: a bare keyword token plus a
        // separate `=`/`{`/`(`.
        t.eq_ignore_ascii_case(kw)
            && toks
                .get(i + 1)
                .is_some_and(|n| matches!(n.trim().chars().next(), Some('=' | '{' | '(')))
    })
}

/// The text a keyword argument carries, starting at token `kw`: a `{...}` block
/// if there is one (SPICE's `VALUE={...}`), otherwise the rest of the line
/// after `kw` and an optional `=`.
///
/// The second element is what the line carries *past* that argument. A `{...}`
/// block can be followed by more text, and without this the extra token would
/// vanish behind the closing brace.
fn keyword_argument(line: &str, kw: usize) -> Result<(String, &str), String> {
    // The keyword may sit in the middle of a whitespace-free token
    // (`VALUE={V(a)*2}`), so start at the token's byte offset rather than at
    // `kw + 1`.
    let Some(&(at, _)) = token_spans(line).get(kw) else {
        return Err(format!("VALUE needs an expression: '{line}'"));
    };
    let rest = &line[at..];
    if let Some(open) = rest.find('{') {
        let close = rest[open..]
            .find('}')
            .map(|i| open + i)
            .ok_or_else(|| format!("VALUE={{...}} is not closed: '{line}'"))?;
        return Ok((
            rest[open + 1..close].trim().to_string(),
            rest[close + 1..].trim(),
        ));
    }
    // `VALUE = expr`: skip the keyword, the `=` and the blanks between them.
    // The expression then runs to the end of the line, so nothing is left over.
    let after = rest
        .trim_start_matches(|c: char| c.is_ascii_alphabetic() || c == '_')
        .trim_start();
    let arg = after.strip_prefix('=').unwrap_or(after).trim();
    if arg.is_empty() {
        return Err(format!("VALUE needs an expression: '{line}'"));
    }
    Ok((arg.to_string(), ""))
}

/// Report the tokens an element card carried but the engine ignored. A `key=value`
/// a deck writer expected to change the device (`M=2`, `TC1=…`) must never
/// vanish without a word; a bare token is a typo worth naming too.
///
/// A tail can carry both classes at once (`R1 a b 1k M=2 junk`), and reporting only
/// the `k=v` half made the junk invisible — the reader saw a clean multiplier and
/// no sign that anything else had been thrown away (backlog-02 O-16).
fn report_unused_tokens(
    diagnostics: &mut Vec<String>,
    lineno: usize,
    name: &str,
    rest: &[&str],
    hint: &str,
) {
    if rest.is_empty() {
        return;
    }
    let params: Vec<&str> = rest
        .iter()
        .filter(|t| t.contains('='))
        .map(|t| t.split('=').next().unwrap_or(t))
        .collect();
    let junk: Vec<&str> = rest.iter().copied().filter(|t| !t.contains('=')).collect();
    match (params.is_empty(), junk.is_empty()) {
        (true, _) => diagnostics.push(format!(
            "line {lineno}: {name}: unexpected token(s) after the value, ignored: {}",
            rest.join(" ")
        )),
        (false, true) => diagnostics.push(format!(
            "line {lineno}: {name}: not modelled, values ignored: {} ({hint})",
            params.join(", ")
        )),
        (false, false) => diagnostics.push(format!(
            "line {lineno}: {name}: not modelled, values ignored: {} ({hint}); \
             unexpected token(s) after the value, ignored: {}",
            params.join(", "),
            junk.join(" ")
        )),
    }
}

/// A value in a value slot: a plain SPICE number, or SPICE's braced arithmetic
/// (`R1 a 0 {2*rl}`, `.model DM D(IS={1e-14*2})` — backlog-02 O-29). ADR-004
/// keeps model parameters numeric, and this is the one way a deck may compute
/// one.
fn parse_value_slot(tok: &str, params: &HashMap<String, f64>) -> Result<f64, String> {
    let t = tok.trim();
    match t.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
        Some(inner) => crate::expr::parse_numeric(inner, params),
        None => parse_value(t),
    }
}

/// A byte-order mark is not part of the first token, and without this the first
/// line came back as `unknown component '\u{feff}'` — a message about an invisible
/// character (backlog-02 O-18).
fn strip_bom(text: &str) -> &str {
    text.strip_prefix('\u{feff}').unwrap_or(text)
}

/// Names a deck uses twice. ngspice warns; we used to say nothing, so two `R1`
/// lines were two components, a second `.model DM` silently replaced the first and
/// a second `.param x` silently replaced the value (backlog-02 O-17).
///
/// Devices and model cards are checked on the *flat* text, where every instance
/// has already been renamed into its own scope (`R1__X1` vs `R1__X2`), so two
/// instances of one subcircuit never look like a duplicate.
fn report_duplicate_devices(text: &str, diagnostics: &mut Vec<String>) {
    // Keyed case-insensitively (SPICE says they are one name), but reported with
    // the spelling the deck used, which is what the reader has to search for.
    let mut seen: HashMap<(u8, String), (String, Vec<usize>)> = HashMap::new();
    for (i, raw) in text.lines().enumerate() {
        let line = raw.split(';').next().unwrap_or("").trim();
        if line.is_empty() || line.starts_with('*') {
            continue;
        }
        let Some(head) = line.split_whitespace().next() else {
            continue;
        };
        // 0 = device, 1 = `.model` card; a directive and a device may share a
        // word without being the same name.
        let (kind, key, spelling) = if is_element(head) {
            (0u8, head.to_ascii_lowercase(), head.to_string())
        } else if head.eq_ignore_ascii_case(".model") {
            match line.split_whitespace().nth(1) {
                Some(name) => (1, name.to_ascii_lowercase(), name.to_string()),
                None => continue,
            }
        } else {
            continue;
        };
        let entry = seen.entry((kind, key)).or_insert((spelling, Vec::new()));
        entry.1.push(i + 1);
    }
    let mut keys: Vec<(u8, String, Vec<usize>)> = seen
        .into_iter()
        .filter(|(_, (_, lines))| lines.len() > 1)
        .map(|((kind, _), (spelling, lines))| (kind, spelling, lines))
        .collect();
    keys.sort();
    for (kind, name, seen_lines) in keys {
        let (what, one) = if kind == 0 {
            ("device name", "device")
        } else {
            (".model card", "card")
        };
        diagnostics.push(format!(
            "duplicate {what} '{}' on lines {}: SPICE identifiers are case-insensitive, \
             so these are one {one} and the later one wins",
            name,
            seen_lines
                .iter()
                .map(usize::to_string)
                .collect::<Vec<_>>()
                .join(" and "),
        ));
    }
}

/// `.param` names a deck declares twice. This runs on the deck *before*
/// subcircuit expansion, where a name's scope is unambiguous: a `.param` inside a
/// subcircuit body is one line per definition, and expanding it twice (once per
/// instance) would otherwise look like a duplicate.
fn report_duplicate_params(text: &str, diagnostics: &mut Vec<String>) {
    let mut seen: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, raw) in text.lines().enumerate() {
        let line = raw.split(';').next().unwrap_or("").trim();
        let Some(head) = line.split_whitespace().next() else {
            continue;
        };
        if !head.eq_ignore_ascii_case(".param") {
            continue;
        }
        let toks: Vec<&str> = line.split_whitespace().skip(1).collect();
        for (key, _) in split_pins_params(&toks).1 {
            seen.entry(key).or_default().push(i + 1);
        }
    }
    let mut keys: Vec<(String, Vec<usize>)> =
        seen.into_iter().filter(|(_, l)| l.len() > 1).collect();
    keys.sort();
    for (name, lines) in keys {
        diagnostics.push(format!(
            "duplicate .param '{}' on lines {}: the later value wins deck-wide",
            name,
            lines
                .iter()
                .map(usize::to_string)
                .collect::<Vec<_>>()
                .join(" and ")
        ));
    }
}

/// Parse a netlist string into a `Schematic`.
///
/// Supported lines (case-insensitive first token):
/// ```text
/// R<name> n1 n2 <value>              C/L: `<name> n1 n2 <value>`
/// V/I<name> n1 n2 DC <v> [AC <mag> [phase]] [WAVE PULSE v1 v2 td tr tf pw per
///                                        | WAVE SINE vo va freq td theta
///                                        | WAVE PWL t1 v1 t2 v2 ...]
/// D<name> n1 n2 [IS=<a> VT=<v>]      L: LED, K: net tie
/// Q<name> c b e <model>              (`.model <name> NPN|PNP(...)`)
/// M<name> d g s [b] <model>          (`.model <name> NMOS|PMOS(...)`)
/// E/G<name> out+ out- c+ c- <gain>   (linear) or `VALUE={expr}`
/// F/H<name> out+ out- V<src> <gain>
/// B<name> n+ n- I|V = <expr>
/// .param <name>=<value>              .model <name> <type> (<params>)
/// ```
/// Lines starting with `*` are comments; `;` starts a comment; `.end` stops
/// parsing. Unknown element types are an error, not a silent skip.
///
/// `.include`/`.inc`, `.lib file [entry]`, `.subckt`/`X` calls, `+`
/// continuations and `.param` substitution are handled by [`load_text`],
/// which flattens them before calling this function.
fn parse_flat(text: &str, diagnostics: &mut Vec<String>) -> Result<Schematic, String> {
    let mut s = Schematic::new();
    let params = parse_params(text);
    let (models, model_diags) = parse_models(text, &params);
    diagnostics.extend(model_diags);
    let (mosfet_cards, mosfet_diags) = parse_mosfet_models(text, &params);
    diagnostics.extend(mosfet_diags);
    let (diode_cards, diode_diags) = parse_diode_models(text, &params);
    diagnostics.extend(diode_diags);
    report_duplicate_devices(text, diagnostics);

    for (lineno, raw) in text.lines().enumerate() {
        // `*` starts a line comment in SPICE; `;` ends a line (SPICE3) and is
        // also how Micro-Cap stores text-area annotations.
        let line = raw.split(';').next().unwrap_or("").trim();
        if line.is_empty() || line.starts_with('*') {
            continue;
        }
        if line.starts_with('.') {
            if matches!(line.split_whitespace().next(), Some(d) if d.eq_ignore_ascii_case(".end") || d.eq_ignore_ascii_case(".endc"))
            {
                break;
            }
            let name = line
                .split_whitespace()
                .next()
                .unwrap_or("")
                .trim_start_matches('.')
                .to_ascii_lowercase();
            // The SPICE form of `.ac` names the sweep type (`.ac dec 10 1 1k`), and
            // the CLI parses only `.ac <f0> <f1> <N>`, sweeping log-spaced. The
            // loader used to accept the SPICE form in silence, so `--netlist-out`
            // wrote a deck the tool itself then refused with `exit 2`
            // (backlog-02 O-31). Say what the engine does instead.
            let toks: Vec<&str> = line.split_whitespace().collect();
            if name == "ac"
                && toks.len() > 1
                && matches!(toks[1].to_ascii_lowercase().as_str(), "dec" | "oct" | "lin")
            {
                diagnostics.push(format!(
                    "line {}: '.ac {} …' is recognized but not implemented; ignored; the \
                     sweep type is not applied — the engine runs '.ac <f0> <f1> <N>', \
                     log-spaced from f0 to f1",
                    lineno + 1,
                    toks[1..].join(" ")
                ));
            } else if NOTICE_DIRECTIVES.contains(&name.as_str()) {
                // `.options` is the one NOTICE whose whole line is parameters, so
                // naming them turns "ignored" into an actionable list.
                let values: Vec<&str> = if matches!(name.as_str(), "option" | "options") {
                    line.split_whitespace().skip(1).collect()
                } else {
                    Vec::new()
                };
                let extra = if values.is_empty() {
                    String::new()
                } else {
                    format!("; not applied: {}", values.join(", "))
                };
                diagnostics.push(format!(
                    "line {}: '.{}' is recognized but not implemented; ignored{}",
                    lineno + 1,
                    name,
                    extra
                ));
            } else if !ACCEPTED_DIRECTIVES.contains(&name.as_str()) {
                diagnostics.push(format!(
                    "line {}: unsupported directive '.{}'; ignored",
                    lineno + 1,
                    name
                ));
            }
            continue;
        }
        let toks: Vec<&str> = line.split_whitespace().collect();
        if toks.len() < 3 {
            return Err(format!("malformed line: '{}'", line));
        }
        // `&toks[0][..1]` would panic on a multi-byte first character (a device
        // named `Ñ1` from a CP125x deck), so take the first `char` instead.
        let Some(first) = toks[0].chars().next() else {
            return Err(format!("malformed line: '{}'", line));
        };
        let name = toks[0].to_string();
        let kind = first.to_ascii_uppercase().to_string();

        match kind.as_str() {
            "R" => {
                if toks.len() < 4 {
                    return Err(format!("R needs n1 n2 value: '{line}'"));
                }
                let n1 = s.net_index(toks[1]);
                let n2 = s.net_index(toks[2]);
                let ohms = parse_value_slot(toks[3], &params)?;
                report_unused_tokens(
                    diagnostics,
                    lineno + 1,
                    &name,
                    &toks[4..],
                    "SPICE multipliers and temperature coefficients (M=, TC1=, TC2=)",
                );
                s.add(Component::Resistor { name, n1, n2, ohms });
            }
            "C" => {
                if toks.len() < 4 {
                    return Err(format!("C needs n1 n2 value: '{}'", line));
                }
                let n1 = s.net_index(toks[1]);
                let n2 = s.net_index(toks[2]);
                let farads = parse_value_slot(toks[3], &params)?;
                report_unused_tokens(
                    diagnostics,
                    lineno + 1,
                    &name,
                    &toks[4..],
                    "SPICE multipliers, initial conditions and tolerances (M=, IC=)",
                );
                s.add(Component::Capacitor {
                    name,
                    n1,
                    n2,
                    farads,
                });
            }
            "L" => {
                if toks.len() < 4 {
                    return Err(format!("L needs n1 n2 value: '{}'", line));
                }
                let n1 = s.net_index(toks[1]);
                let n2 = s.net_index(toks[2]);
                let henries = parse_value_slot(toks[3], &params)?;
                report_unused_tokens(
                    diagnostics,
                    lineno + 1,
                    &name,
                    &toks[4..],
                    "SPICE multipliers and initial conditions (M=, IC=)",
                );
                s.add(Component::Inductor {
                    name,
                    n1,
                    n2,
                    henries,
                });
            }
            "V" => {
                // V n1 n2 [DC <v>] [AC <v> [<phase>]] [PULSE|SINE|PWL|EXP|SFFM …],
                // or `V n1 n2 <v>`: ngspice lets a source carry a bare value, and
                // `I1 a 0 5m` always did, so the asymmetry was ours alone
                // (decision 02:Q-08 a).
                let n1 = s.net_index(toks[1]);
                let n2 = s.net_index(toks[2]);
                // SPICE lets a source carry only an AC value; its DC level is then
                // zero, and a deck that says so is not an error. The same holds for
                // a bare transient spec: the waveform *is* the value, so the DC
                // level a DC operating point sees is zero.
                let (dc, opt_start) = if toks.len() > 3 && toks[3].eq_ignore_ascii_case("AC") {
                    (0.0, 3)
                } else if toks.len() > 3 && toks[3].eq_ignore_ascii_case("DC") {
                    // `V1 a 0 DC` has nothing after the keyword; the old guard
                    // (`toks.len() > 4`) fell through to the bare-value reading and
                    // reported `invalid number: ''`.
                    let Some(v) = toks.get(4) else {
                        return Err(format!("V needs a value after DC: '{line}'"));
                    };
                    (parse_value_slot(v, &params)?, 5)
                } else if toks.len() > 3 && wave_spec(&toks, 3).is_some() {
                    (0.0, 3)
                } else if toks.len() > 4
                    && toks[3].eq_ignore_ascii_case("WAVE")
                    && wave_spec(&toks, 4).is_some()
                {
                    // `WAVE PULSE(…)` is the same source written with the keyword
                    // spelled out, and it says just as little about the DC level as
                    // the bare form does. The diagnostic below promises the
                    // waveform "with or without 'WAVE'", so both have to load.
                    (0.0, 3)
                } else if toks.len() > 3
                    && let Ok(v) = parse_value_slot(toks[3], &params)
                {
                    (v, 4)
                } else {
                    return Err(format!(
                        "V needs 'DC <v>', 'AC <v>', a bare value or a transient waveform \
                         ('PULSE(...)'/'SINE(...)'/'PWL(...)'/'EXP(...)'/'SFFM(...)'): '{}'",
                        line
                    ));
                };
                let (ac_mag, ac_phase, wave) =
                    parse_source_options(&toks, opt_start, line, &params)?;
                s.add(Component::VoltageSource {
                    name,
                    n1,
                    n2,
                    dc,
                    ac_mag,
                    ac_phase,
                    wave,
                });
            }
            "I" => {
                // I n1 n2 DC <amps> [AC <v> [<phase>]] [WAVE …]  (also accepts a bare
                // value or a bare transient spec, like `V`)
                if toks.len() < 4 {
                    return Err(format!("I needs n1 n2 amps: '{}'", line));
                }
                let n1 = s.net_index(toks[1]);
                let n2 = s.net_index(toks[2]);
                let has_dc = toks.len() > 3 && toks[3].eq_ignore_ascii_case("DC");
                let only_ac = toks.len() > 3 && toks[3].eq_ignore_ascii_case("AC");
                let bare_wave = toks.len() > 3 && wave_spec(&toks, 3).is_some();
                let (dc, opt_start) = if has_dc {
                    // `I1 a 0 DC` reached `parse_value("DC")` and came back as
                    // `invalid number: ''` — a complaint about the number, not
                    // about the missing one (backlog-02 O-30).
                    let Some(v) = toks.get(4) else {
                        return Err(format!("I needs a value after DC: '{line}'"));
                    };
                    (parse_value_slot(v, &params)?, 5)
                } else if only_ac || bare_wave {
                    (0.0, 3)
                } else {
                    (parse_value_slot(toks[3], &params)?, 4)
                };
                let (ac_mag, ac_phase, wave) =
                    parse_source_options(&toks, opt_start, line, &params)?;
                s.add(Component::CurrentSource {
                    name,
                    n1,
                    n2,
                    dc,
                    ac_mag,
                    ac_phase,
                    wave,
                });
            }
            "D" => {
                if toks.len() < 3 {
                    return Err(format!("D needs n1 n2: '{}'", line));
                }
                let n1 = s.net_index(toks[1]);
                let n2 = s.net_index(toks[2]);
                let mut is = 1e-12;
                let mut vt = crate::solver::VT;
                for pair in toks.iter().skip(3) {
                    if let Some(kv) = pair.split_once('=') {
                        match kv.0.to_ascii_uppercase().as_str() {
                            "IS" => is = parse_value_slot(kv.1, &params)?,
                            "VT" => vt = parse_value_slot(kv.1, &params)?,
                            "N" => vt = parse_value_slot(kv.1, &params)? * crate::solver::VT,
                            other => diagnostics.push(format!(
                                "line {}: {name}: parameter {other} is not modelled; the value is ignored",
                                lineno + 1
                            )),
                        }
                    }
                }
                // The model is the first trailing token that is not a `k=v`
                // parameter, so what follows it is a flag the engine has no
                // model for (`OFF`, `IC=…`) and must not swallow.
                let model_idx = toks.iter().skip(3).position(|t| !t.contains('='));
                if let Some(mi) = model_idx.map(|i| i + 3) {
                    let m = toks[mi];
                    let key = m.to_ascii_uppercase();
                    match diode_cards.get(&key) {
                        Some(card) => {
                            is = card.is;
                            vt = card.vt;
                        }
                        None => diagnostics.push(format!(
                            "line {}: {name} references model '{m}', which was not found; the defaults IS=1e-12, VT=25.85 mV are used",
                            lineno + 1
                        )),
                    }
                    // The `k=v` tail is already reported by the loop above, so
                    // only the bare flags are named here.
                    let flags: Vec<&str> = toks[mi + 1..]
                        .iter()
                        .copied()
                        .filter(|t| !t.contains('='))
                        .collect();
                    report_unused_tokens(
                        diagnostics,
                        lineno + 1,
                        &name,
                        &flags,
                        "operating-point flags and initial conditions (OFF, IC=)",
                    );
                }
                s.add(Component::Diode {
                    name,
                    n1,
                    n2,
                    is,
                    vt,
                });
            }
            "B" => {
                // B<name> n+ n- I = <expr>   (or `V = <expr>`), and the compact
                // `B1 out 0 V=V(in)*2` ngspice also accepts: four whitespace
                // tokens, not five, and the check used to demand five
                // (backlog-02 O-13).
                if toks.len() < 4 {
                    return Err(format!("B needs n+ n- I|V = expr: '{}'", line));
                }
                let eq = line
                    .find('=')
                    .ok_or_else(|| format!("B source needs 'I =' or 'V =': '{}'", line))?;
                let head = line[..eq].trim_end();
                let ty = head
                    .split_whitespace()
                    .next_back()
                    .unwrap_or("")
                    .to_ascii_uppercase();
                if ty != "I" && ty != "V" {
                    return Err(format!("B source needs 'I =' or 'V =': '{}'", line));
                }
                // A `.param` value may have arrived braced (`B1 o 0 V = {2*rl}`),
                // and the expression engine has no braces.
                let expr_src = line[eq + 1..]
                    .trim()
                    .strip_prefix('{')
                    .and_then(|s| s.strip_suffix('}'))
                    .unwrap_or(line[eq + 1..].trim())
                    .to_string();
                let n1 = s.net_index(toks[1]);
                let n2 = s.net_index(toks[2]);
                let expr = crate::expr::parse(&expr_src, &params, &mut |name| s.net_index(name))
                    .map_err(|e| format!("B source '{}': {}", name, e))?;
                s.add(Component::Behavioral {
                    name,
                    n1,
                    n2,
                    is_voltage: ty == "V",
                    expr,
                    src: expr_src,
                });
            }
            "U" => {
                // U<name> <nodes…> MODEL — a device that needs a macro-model:
                //   UD1208 / LM13600 — К140УД12-class OTA, 8 pins
                //     (BAL1, -IN, +IN, V-, BAL2, OUT, V+, ISET)
                //   TL072 / TL074 — op-amp, 3 pins (+IN, -IN, OUT)
                let model = toks[toks.len() - 1].to_ascii_uppercase();
                let is_ota = matches!(
                    model.as_str(),
                    "UD1208" | "140УД12" | "К140УД12" | "LM13600" | "LM13700"
                );
                let is_op = matches!(model.as_str(), "TL072" | "TL074" | "TL071" | "TL075");
                if !is_ota && !is_op {
                    return Err(format!(
                        "U needs a known model (UD1208, TL072, ...): '{line}'"
                    ));
                }
                let pins = if is_ota { 8 } else { 3 };
                if toks.len() < pins + 2 {
                    return Err(format!("U{model} needs {pins} nodes: '{line}'"));
                }
                let nets: Vec<String> = toks[1..=pins].iter().map(|t| t.to_string()).collect();
                let mut params = std::collections::HashMap::new();
                if is_ota {
                    params.insert("ISET".to_string(), 15e-6);
                    params.insert("AU".to_string(), 5.0e4);
                    params.insert("F1".to_string(), 1.0e5);
                    params.insert("II".to_string(), 5e-9);
                    params.insert("RIN".to_string(), 1.0e12);
                    params.insert("VSAT".to_string(), 10.0);
                    crate::devices::expand_ud1208(&mut s, &name, &nets, &params)?;
                } else {
                    params.insert("A".to_string(), 2.0e5);
                    params.insert("GBW".to_string(), 3.0e6);
                    params.insert("CP".to_string(), 10e-12);
                    params.insert("VSAT".to_string(), 10.0);
                    params.insert("II".to_string(), 60e-9);
                    crate::devices::expand_opamp(&mut s, &name, &nets, &params)?;
                }
            }
            "Q" => {
                // Q<name> c b e <model>   or   Q<name> c b e <substrate> <model>
                if toks.len() < 5 {
                    return Err(format!("Q needs c b e model: '{line}'"));
                }
                let nc = s.net_index(toks[1]);
                let nb = s.net_index(toks[2]);
                let ne = s.net_index(toks[3]);
                // SPICE's fourth terminal is the substrate, and for a Level 1 card
                // it is tied to the collector — the same junction the engine
                // models. So the model is whichever of the two trailing tokens
                // actually names a card; before this the substrate slot was read
                // as the model name and the deck died with a message about a name
                // the author never wrote (backlog-02 O-28).
                let model_idx = (4..toks.len())
                    .find(|&i| models.contains_key(&toks[i].to_ascii_uppercase()))
                    .unwrap_or_else(|| {
                        (4..toks.len())
                            .rev()
                            .find(|&i| !toks[i].contains('='))
                            .unwrap_or(4)
                    });
                let Some(model) = toks.get(model_idx).copied() else {
                    return Err(format!("Q needs c b e model: '{line}'"));
                };
                // A transistor must reference a real NPN/PNP card: silently
                // substituting default parameters is how decks produce plausible
                // but wrong operating points.
                let Some(card) = models.get(&model.to_ascii_uppercase()) else {
                    return Err(format!(
                        "{} references model '{}', which is not a supported NPN/PNP card",
                        name, model
                    ));
                };
                report_unused_tokens(
                    diagnostics,
                    lineno + 1,
                    &name,
                    &toks[model_idx + 1..],
                    "area, temperature and operating-point overrides (AREA=, TEMP=, OFF, IC=)",
                );

                let (internal, (rb, rc, re)) = s.bjt_ohmic(&name, (card.rb, card.rc, card.re));
                s.add(Component::Bjt {
                    name,
                    nc,
                    nb,
                    ne,
                    npn: card.npn,
                    is: card.is,
                    bf: card.bf,
                    br: card.br,
                    vaf: card.vaf,
                    cje: card.cje,
                    cjc: card.cjc,
                    cjs: card.cjs,
                    rb,
                    rc,
                    re,
                    tf: card.tf,
                    tr: card.tr,
                    ise: card.ise,
                    isc: card.isc,
                    ikf: card.ikf,
                    ikr: card.ikr,
                    nf: card.nf,
                    nr: card.nr,
                    ne_coef: card.ne,
                    nc_coef: card.nc,
                    internal,
                });
            }
            "E" | "G" => {
                // E out+ out- VALUE={expr} | POLY(n) ... | c+ c- gain
                // The keyword forms are recognised by a *token* whose alphabetic
                // head is the keyword, never by a substring search: a net called
                // `outvalue` used to be read as a VALUE source.
                if let Some(kw) = source_keyword(&toks, "VALUE") {
                    if toks.len() < 3 {
                        return Err(format!("{kind} VALUE needs out+ out-: '{line}'"));
                    }
                    let n1 = s.net_index(toks[1]);
                    let n2 = s.net_index(toks[2]);
                    let (expr_src, tail) = keyword_argument(line, kw)
                        .map_err(|e| format!("{kind} source '{name}': {e}"))?;
                    let expr = crate::expr::parse(&expr_src, &params, &mut |n| s.net_index(n))
                        .map_err(|e| format!("{kind} source '{name}': {e}"))?;
                    let tail: Vec<&str> = tail.split_whitespace().collect();
                    report_unused_tokens(
                        diagnostics,
                        lineno + 1,
                        &name,
                        &tail,
                        "keywords after the VALUE block (POLY=, TABLE=, TD=)",
                    );
                    s.add(Component::Behavioral {
                        name,
                        n1,
                        n2,
                        is_voltage: kind == "E",
                        expr,
                        src: expr_src,
                    });
                    continue;
                }
                if source_keyword(&toks, "POLY").is_some() {
                    return Err(format!(
                        "{} POLY(...) is not implemented yet; use {} VALUE={{expr}} or a B source",
                        kind, kind
                    ));
                }
                for kw in ["PWL", "TABLE", "LAPLACE"] {
                    if source_keyword(&toks, kw).is_some() {
                        return Err(format!(
                            "{} {kw}(...) is not implemented; use {kind} VALUE={{expr}} or a B source",
                            kind
                        ));
                    }
                }
                // E out+ out- c+ c- gain  (VCVS); G out+ out- c+ c- gain (VCCS)
                if toks.len() < 6 {
                    return Err(format!("{} needs out+ out- c+ c- gain: '{}'", kind, line));
                }
                let n1 = s.net_index(toks[1]);
                let n2 = s.net_index(toks[2]);
                let c1 = s.net_index(toks[3]);
                let c2 = s.net_index(toks[4]);
                let gain = parse_value_slot(toks[5], &params)?;
                // Only the first controlling pair and the first gain are read;
                // anything past them is not modelled and must be named.
                report_unused_tokens(
                    diagnostics,
                    lineno + 1,
                    &name,
                    &toks[6..],
                    "extra controlling pairs, POLY/TABLE coefficients and temperature terms \
                     (TEMP=, TD=)",
                );
                if kind == "E" {
                    s.add(Component::Vcvs {
                        name,
                        n1,
                        n2,
                        c1,
                        c2,
                        gain,
                    });
                } else {
                    s.add(Component::Vccs {
                        name,
                        n1,
                        n2,
                        c1,
                        c2,
                        gain,
                    });
                }
            }
            "F" | "H" => {
                // F out+ out- Vname gain  (CCCS); H out+ out- Vname gain (CCVS)
                if toks.len() < 5 {
                    return Err(format!("{} needs out+ out- Vsource gain: '{}'", kind, line));
                }
                let n1 = s.net_index(toks[1]);
                let n2 = s.net_index(toks[2]);
                let sense_name = toks[3].to_string();
                let gain = parse_value_slot(toks[4], &params)?;
                // A nonlinear form (`POLY(n)`, `TABLE`) would leave the device a
                // plain linear CCCS/CCVS, so the token has to be named loudly
                // rather than dropped.
                report_unused_tokens(
                    diagnostics,
                    lineno + 1,
                    &name,
                    &toks[5..],
                    "POLY/TABLE coefficients and temperature terms (TEMP=)",
                );
                if kind == "F" {
                    s.add(Component::Cccs {
                        name,
                        n1,
                        n2,
                        sense: sense_name,
                        gain,
                    });
                } else {
                    s.add(Component::Ccvs {
                        name,
                        n1,
                        n2,
                        sense: sense_name,
                        gain,
                    });
                }
            }
            "M" => {
                // Mname drain gate source [bulk] model [W=.. L=.. VTH=.. KP=.. ...]
                let n1 = s.net_index(toks[1]);
                let n2 = s.net_index(toks[2]);
                let n3 = s.net_index(toks[3]);
                // `Mname drain gate source [bulk] model [params]`: the bulk is
                // optional, so the model is the last token that is not a
                // `key=value` parameter, and the bulk is the one before it.
                let model_idx = mosfet_model_index(&toks)
                    .ok_or_else(|| format!("M needs drain gate source [bulk] model: '{line}'"))?;
                let model = toks[model_idx];
                if !mosfet_cards.contains_key(&model.to_ascii_uppercase()) {
                    let known: Vec<&str> =
                        mosfet_cards.keys().take(6).map(String::as_str).collect();
                    return Err(format!(
                        "{} references model '{}', which is not a supported Level 1 NMOS/PMOS \
                         card (defined: {})",
                        name,
                        model,
                        known.join(", ")
                    ));
                }
                let n4 = if model_idx >= 5 {
                    Some(s.net_index(toks[model_idx - 1]))
                } else {
                    None
                };
                let card = &mosfet_cards[&model.to_ascii_uppercase()];
                let mut vth = card.vth;
                let mut kp = card.kp;
                let mut lambda = card.lambda;
                let mut gamma = card.gamma;
                let mut phi = card.phi;
                let mut w = card.w;
                let mut l = card.l;
                let mut cgs = card.cgs;
                let mut cgd = card.cgd;
                let mut cgb = card.cgb;
                let mut cbd = card.cbd;
                let mut cbs = card.cbs;
                let mut bis = card.bis;
                let mut pb = card.pb;
                let mut rd = card.rd;
                let mut rs = card.rs;
                let mut unknown_inline: Vec<String> = Vec::new();
                for pair in toks.iter().filter(|t| t.contains('=')) {
                    let Some((k, v)) = pair.split_once('=') else {
                        continue;
                    };
                    let key = k.trim_matches(|c: char| c == '(' || c == ')' || c == ',');
                    let value = v.trim_matches(|c: char| c == '(' || c == ')' || c == ',');
                    let Ok(val) = parse_value_slot(value, &params) else {
                        // A value that does not read is a typo (`W=1uu`) or an
                        // unsubstituted parameter; either way it must not vanish.
                        diagnostics.push(format!(
                            "line {}: {name}: parameter {key}={value} could not be read; \
                             the model's own value is used",
                            lineno + 1
                        ));
                        continue;
                    };
                    match key.to_ascii_uppercase().as_str() {
                        "VTO" | "VTH" => vth = val,
                        "KP" => kp = val,
                        "LAMBDA" => lambda = val,
                        "GAMMA" => gamma = val,
                        "PHI" => phi = val,
                        "W" => w = val,
                        "L" => l = val,
                        "CGS" => cgs = val,
                        "CGD" => cgd = val,
                        "CGB" => cgb = val,
                        "CBD" => cbd = val,
                        "CBS" => cbs = val,
                        "IS" => bis = val,
                        "PB" => pb = val,
                        "RD" | "RS" => {
                            let target = if key.eq_ignore_ascii_case("RD") {
                                &mut rd
                            } else {
                                &mut rs
                            };
                            if val < 0.0 {
                                diagnostics.push(format!(
                                    "{name}: inline {key} must not be negative (got {val}); \
                                     the value is ignored"
                                ));
                            } else {
                                *target = val;
                            }
                        }
                        other => unknown_inline.push(other.to_string()),
                    }
                }
                unknown_inline.sort();
                unknown_inline.dedup();
                if !unknown_inline.is_empty() {
                    diagnostics.push(format!(
                        "line {}: {name}: inline parameters not modelled, values ignored: {}",
                        lineno + 1,
                        unknown_inline.join(", ")
                    ));
                }
                if bis < 0.0 {
                    diagnostics.push(format!(
                        "{name}: inline IS must not be negative (got {bis}); \
                         the value is ignored"
                    ));
                    bis = card.bis;
                }
                if pb <= 0.0 {
                    diagnostics.push(format!(
                        "{name}: inline PB must be positive (got {pb}); \
                         the value is ignored"
                    ));
                    pb = card.pb;
                }
                for (k, v, keep) in [
                    ("CGS", &mut cgs, card.cgs),
                    ("CGD", &mut cgd, card.cgd),
                    ("CGB", &mut cgb, card.cgb),
                    ("CBD", &mut cbd, card.cbd),
                    ("CBS", &mut cbs, card.cbs),
                ] {
                    if *v < 0.0 {
                        diagnostics.push(format!(
                            "{name}: inline {k} must not be negative (got {v:e}); \
                             the value is ignored"
                        ));
                        *v = keep;
                    }
                }
                let (internal, (rd, rs)) = s.mosfet_ohmic(&name, (rd, rs));
                s.add(Component::Mosfet {
                    name,
                    n1,
                    n2,
                    n3,
                    n4,
                    nmos: card.nmos,
                    vth,
                    kp,
                    lambda,
                    gamma,
                    phi,
                    w,
                    l,
                    cgs,
                    cgd,
                    cgb,
                    cbd,
                    cbs,
                    bis,
                    pb,
                    rd,
                    rs,
                    internal,
                });
            }
            other => {
                return Err(format!(
                    "unknown component '{}' in '{}' (S/W switches, K net ties, P \
                     potentiometers, J, T, U and E/G POLY/TABLE forms are not \
                     implemented yet; E/G VALUE={{expr}} is)",
                    other, line
                ));
            }
        }
    }
    resolve_sense_names(&mut s)?;
    Ok(s)
}

/// SPICE identifiers are case-insensitive, so `F1 out 0 vsense 10` must find the
/// source the deck calls `Vsense`. Without this the sense lookup is an exact
/// string match and the deck is rejected with "senses 'vsense' which is not a
/// voltage source" — a false statement about a source that is right there.
///
/// The flip side is that `V1` and `v1` name *one* device, so a deck holding both
/// leaves the table no way to choose: it used to keep the last spelling and
/// silently bound `F`/`H`/`I(...)` to a different source (x100 on the result).
/// Per decision Q-02 the case of identifiers stays as it is, and a collision is
/// refused by name instead.
fn resolve_sense_names(s: &mut Schematic) -> Result<(), String> {
    let mut known: HashMap<String, String> = HashMap::new();
    for c in &s.components {
        let branch = matches!(
            c,
            Component::VoltageSource { .. }
                | Component::Vcvs { .. }
                | Component::Ccvs { .. }
                | Component::Behavioral {
                    is_voltage: true,
                    ..
                }
        );
        if branch
            && let Some(previous) =
                known.insert(c.name().to_ascii_lowercase(), c.name().to_string())
            && previous != *c.name()
        {
            return Err(format!(
                "'{previous}' and '{}' are the same device: SPICE identifiers are \
                 case-insensitive, so a sense reference (F/H/I(...)) cannot choose between them",
                c.name()
            ));
        }
    }
    for c in &mut s.components {
        match c {
            Component::Cccs { sense, .. } | Component::Ccvs { sense, .. } => {
                if let Some(real) = known.get(&sense.to_ascii_lowercase()) {
                    *sense = real.clone();
                }
            }
            Component::Behavioral { expr, .. } => expr.rename_branches(&known),
            _ => {}
        }
    }
    Ok(())
}

/// Parse a netlist string into a `Schematic`, resolving includes, subcircuits
/// and parameters relative to the current directory.
pub fn parse(text: &str) -> Result<Schematic, String> {
    load_text(text, None, &[]).map(|l| l.schematic)
}

/// Make a net name safe for the whitespace-delimited netlist grammar (KiCAD
/// labels may contain spaces or quotes, e.g. `HP Out`).
fn sanitize_net(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_whitespace() || matches!(c, '(' | ')' | '"' | '\'') {
                '_'
            } else {
                c
            }
        })
        .collect()
}

/// Serialize a schematic back to netlist text.
pub fn to_netlist(s: &Schematic) -> String {
    /// Build a SPICE reference token, adding the kind letter only if the stored
    /// name does not already start with it (names carry their prefix, e.g. from
    /// netlist parsing or KiCAD `Reference` fields).
    fn ref_token(letter: char, name: &str) -> String {
        match name.chars().next() {
            Some(c) if c.eq_ignore_ascii_case(&letter) => name.to_string(),
            _ if name.is_empty() => letter.to_string(),
            _ => format!("{letter}{name}"),
        }
    }

    // Sanitize net names once so the serialized text round-trips through the
    // whitespace-delimited parser.
    let mut sanitized = s.clone();
    let mut taken: HashSet<String> = HashSet::new();
    for n in &mut sanitized.nets {
        let mut name = sanitize_net(&n.name);
        // Two different nets can sanitize to the same token; keep them apart.
        if !taken.insert(name.to_ascii_lowercase()) {
            let base = name.clone();
            let mut k = 2;
            loop {
                name = format!("{base}_{k}");
                if taken.insert(name.to_ascii_lowercase()) {
                    break;
                }
                k += 1;
            }
        }
        n.name = name;
    }
    let s = &sanitized;

    fn wave_suffix(wave: &SourceWaveform) -> String {
        match wave {
            SourceWaveform::Dc => String::new(),
            SourceWaveform::Pulse {
                v1,
                v2,
                td,
                tr,
                tf,
                pw,
                period,
            } => {
                format!(
                    " WAVE PULSE {} {} {} {} {} {} {}",
                    v1, v2, td, tr, tf, pw, period
                )
            }
            SourceWaveform::Pwl { points } => {
                let mut out = String::from(" WAVE PWL");
                for (t, v) in points {
                    out.push_str(&format!(" {t} {v}"));
                }
                out
            }
            SourceWaveform::Sine {
                vo,
                va,
                freq,
                td,
                theta,
            } => {
                format!(" WAVE SINE {} {} {} {} {}", vo, va, freq, td, theta)
            }
            SourceWaveform::Exp {
                v1,
                v2,
                td1,
                tau1,
                td2,
                tau2,
            } => {
                format!(" WAVE EXP {} {} {} {} {} {}", v1, v2, td1, tau1, td2, tau2)
            }
            SourceWaveform::Sffm {
                vo,
                va,
                fc,
                mdfs,
                fs,
            } => {
                format!(" WAVE SFFM {} {} {} {} {}", vo, va, fc, mdfs, fs)
            }
        }
    }

    let mut out = String::new();
    // `.model` cards go after every component, not next to the device that needs
    // them: interleaved, the card of a transistor landed between its own line and
    // the parasitic resistors it also wrote, and the second pass emitted the same
    // two blocks the other way round — `t1 != t2` for a deck whose circuit never
    // changed (backlog-02 O-20).
    let mut cards: Vec<String> = Vec::new();
    // Diodes are the one device whose model the schematic does not keep, so the
    // card is rebuilt from the parameters. Diodes that share those parameters get
    // one card, which is what the deck they came from had (backlog-02 O-21).
    let mut diode_cards: HashMap<(u64, u64), String> = HashMap::new();
    for c in &s.components {
        match c {
            Component::Resistor { name, n1, n2, ohms } => {
                out.push_str(&format!(
                    "{} {} {} {}\n",
                    ref_token('R', name),
                    s.nets[*n1].name,
                    s.nets[*n2].name,
                    format_value(*ohms)
                ));
            }
            Component::Capacitor {
                name,
                n1,
                n2,
                farads,
            } => {
                out.push_str(&format!(
                    "{} {} {} {}\n",
                    ref_token('C', name),
                    s.nets[*n1].name,
                    s.nets[*n2].name,
                    format_value(*farads)
                ));
            }
            Component::Inductor {
                name,
                n1,
                n2,
                henries,
            } => {
                out.push_str(&format!(
                    "{} {} {} {}\n",
                    ref_token('L', name),
                    s.nets[*n1].name,
                    s.nets[*n2].name,
                    format_value(*henries)
                ));
            }
            Component::VoltageSource {
                name,
                n1,
                n2,
                dc,
                ac_mag,
                ac_phase,
                wave,
            } => {
                let wstr = wave_suffix(wave);
                let phase_str = if *ac_phase != 0.0 {
                    format!(" {}", format_value(*ac_phase))
                } else {
                    String::new()
                };
                out.push_str(&format!(
                    "{} {} {} DC {} AC {}{}{}\n",
                    ref_token('V', name),
                    s.nets[*n1].name,
                    s.nets[*n2].name,
                    format_value(*dc),
                    format_value(*ac_mag),
                    phase_str,
                    wstr
                ));
            }
            Component::CurrentSource {
                name,
                n1,
                n2,
                dc,
                ac_mag,
                ac_phase,
                wave,
            } => {
                let wstr = wave_suffix(wave);
                let phase_str = if *ac_phase != 0.0 {
                    format!(" {}", format_value(*ac_phase))
                } else {
                    String::new()
                };
                out.push_str(&format!(
                    "{} {} {} DC {} AC {}{}{}\n",
                    ref_token('I', name),
                    s.nets[*n1].name,
                    s.nets[*n2].name,
                    format_value(*dc),
                    format_value(*ac_mag),
                    phase_str,
                    wstr
                ));
            }
            Component::Diode {
                name,
                n1,
                n2,
                is,
                vt,
            } => {
                // The schematic keeps a diode's `IS`/`VT` but not the card it came
                // from, so writing them inline lost the card on the way out and two
                // diodes that shared one card came back as two independent ones
                // (backlog-02 O-21). Group by the parameters instead: equal
                // parameters get one card, which is the deck that produced them.
                let key = (is.to_bits(), vt.to_bits());
                let model = match diode_cards.get(&key) {
                    Some(m) => m.clone(),
                    None => {
                        let m = format!("{}_model", ref_token('D', name));
                        cards.push(format!(
                            ".model {m} D (IS={} VT={})\n",
                            format_value(*is),
                            format_value(*vt)
                        ));
                        let _ = diode_cards.insert(key, m.clone());
                        m
                    }
                };
                out.push_str(&format!(
                    "{} {} {} {}\n",
                    ref_token('D', name),
                    s.nets[*n1].name,
                    s.nets[*n2].name,
                    model
                ));
            }
            Component::Behavioral {
                name,
                n1,
                n2,
                is_voltage,
                expr,
                ..
            } => {
                let names = |i: usize| s.nets[i].name.clone();
                out.push_str(&format!(
                    "{} {} {} {} = {}\n",
                    ref_token('B', name),
                    s.nets[*n1].name,
                    s.nets[*n2].name,
                    if *is_voltage { "V" } else { "I" },
                    expr.to_spice(&names)
                ));
            }
            Component::Bjt {
                name,
                nc,
                nb,
                ne,
                npn,
                is,
                bf,
                br,
                vaf,
                cje,
                cjc,
                cjs,
                rb,
                rc,
                re,
                tf,
                tr,
                ise,
                isc,
                ikf,
                ikr,
                nf,
                nr,
                ne_coef,
                nc_coef,
                internal,
            } => {
                let model = format!("{}_model", ref_token('Q', name));
                let [ci, bi, ei] = internal.unwrap_or([*nc, *nb, *ne]);
                out.push_str(&format!(
                    "{} {} {} {} {}\n",
                    ref_token('Q', name),
                    s.nets[ci].name,
                    s.nets[bi].name,
                    s.nets[ei].name,
                    model
                ));
                // The ohmic parasitics live between the external pins and the
                // intrinsic nodes, so they are written out as explicit
                // resistors instead of model parameters: that is the same
                // circuit and re-parses to the same device.
                for (tag, ext, intr, r) in [
                    ("RC", *nc, ci, rc),
                    ("RB", *nb, bi, rb),
                    ("RE", *ne, ei, re),
                ] {
                    if *r > 0.0 {
                        out.push_str(&format!(
                            "R{} {} {} {}\n",
                            format_args!("{}_{}", ref_token('Q', name), tag),
                            s.nets[ext].name,
                            s.nets[intr].name,
                            format_value(*r)
                        ));
                    }
                }
                let mut card = format!(
                    "IS={} BF={} BR={}",
                    format_value(*is),
                    format_value(*bf),
                    format_value(*br)
                );
                if *vaf > 0.0 {
                    card.push_str(&format!(" VAF={}", format_value(*vaf)));
                }
                for (k, v) in [
                    ("CJE", cje),
                    ("CJC", cjc),
                    ("CJS", cjs),
                    ("TF", tf),
                    ("TR", tr),
                    ("ISE", ise),
                    ("ISC", isc),
                    ("IKF", ikf),
                    ("IKR", ikr),
                ] {
                    if *v > 0.0 {
                        card.push_str(&format!(" {k}={}", format_value(*v)));
                    }
                }
                for (k, v, def) in [
                    ("NF", nf, 1.0),
                    ("NR", nr, 1.0),
                    ("NE", ne_coef, 1.5),
                    ("NC", nc_coef, 2.0),
                ] {
                    if (*v - def).abs() > f64::EPSILON {
                        card.push_str(&format!(" {k}={}", format_value(*v)));
                    }
                }
                cards.push(format!(
                    ".model {} {} ({})\n",
                    model,
                    if *npn { "NPN" } else { "PNP" },
                    card
                ));
            }
            Component::Vcvs {
                name,
                n1,
                n2,
                c1,
                c2,
                gain,
            } => {
                out.push_str(&format!(
                    "{} {} {} {} {} {}\n",
                    ref_token('E', name),
                    s.nets[*n1].name,
                    s.nets[*n2].name,
                    s.nets[*c1].name,
                    s.nets[*c2].name,
                    format_value(*gain)
                ));
            }
            Component::Vccs {
                name,
                n1,
                n2,
                c1,
                c2,
                gain,
            } => {
                out.push_str(&format!(
                    "{} {} {} {} {} {}\n",
                    ref_token('G', name),
                    s.nets[*n1].name,
                    s.nets[*n2].name,
                    s.nets[*c1].name,
                    s.nets[*c2].name,
                    format_value(*gain)
                ));
            }
            Component::Cccs {
                name,
                n1,
                n2,
                sense,
                gain,
            } => {
                out.push_str(&format!(
                    "{} {} {} {} {}\n",
                    ref_token('F', name),
                    s.nets[*n1].name,
                    s.nets[*n2].name,
                    sense,
                    format_value(*gain)
                ));
            }
            Component::Ccvs {
                name,
                n1,
                n2,
                sense,
                gain,
            } => {
                out.push_str(&format!(
                    "{} {} {} {} {}\n",
                    ref_token('H', name),
                    s.nets[*n1].name,
                    s.nets[*n2].name,
                    sense,
                    format_value(*gain)
                ));
            }
            Component::Mosfet {
                name,
                n1,
                n2,
                n3,
                n4,
                nmos,
                vth,
                kp,
                lambda,
                gamma,
                phi,
                w,
                l,
                cgs,
                cgd,
                cgb,
                cbd,
                cbs,
                bis,
                pb,
                rd,
                rs,
                internal,
            } => {
                let n4_name = n4
                    .map(|n| s.nets[n].name.clone())
                    .unwrap_or_else(|| s.nets[*n3].name.clone());
                let model = format!("{}_model", ref_token('M', name));
                let [di, si] = internal.unwrap_or([*n1, *n3]);
                out.push_str(&format!(
                    "{} {} {} {} {} {}\n",
                    ref_token('M', name),
                    s.nets[di].name,
                    s.nets[*n2].name,
                    s.nets[si].name,
                    n4_name,
                    model
                ));
                for (tag, ext, intr, r) in [("RD", *n1, di, rd), ("RS", *n3, si, rs)] {
                    if *r > 0.0 {
                        out.push_str(&format!(
                            "R{} {} {} {}\n",
                            format_args!("{}_{}", ref_token('M', name), tag),
                            s.nets[ext].name,
                            s.nets[intr].name,
                            format_value(*r)
                        ));
                    }
                }
                let mut card = format!(
                    "LEVEL=1 W={} L={} VTH={} KP={}",
                    format_value(*w),
                    format_value(*l),
                    format_value(*vth),
                    format_value(*kp)
                );
                card.push_str(&format!(
                    " LAMBDA={} GAMMA={} PHI={}",
                    format_value(*lambda),
                    format_value(*gamma),
                    format_value(*phi)
                ));
                for (k, v) in [
                    ("CGS", cgs),
                    ("CGD", cgd),
                    ("CGB", cgb),
                    ("CBD", cbd),
                    ("CBS", cbs),
                ] {
                    if *v > 0.0 {
                        card.push_str(&format!(" {k}={}", format_value(*v)));
                    }
                }
                // IS = 0 is a real setting (it disables the body diodes), so it is
                // written whenever it differs from the SPICE default.
                if (*bis - 1e-14).abs() > f64::EPSILON {
                    card.push_str(&format!(" IS={}", format_value(*bis)));
                }
                if (*pb - 0.8).abs() > f64::EPSILON {
                    card.push_str(&format!(" PB={}", format_value(*pb)));
                }
                cards.push(format!(
                    ".model {} {} ({})\n",
                    model,
                    if *nmos { "NMOS" } else { "PMOS" },
                    card
                ));
            }
        }
    }
    for card in cards {
        out.push_str(&card);
    }
    out.push_str(".end\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_parse() {
        let src = "* test\nV1 in 0 DC 5 AC 1\nR1 in mid 1k\nC1 mid 0 10u\n.end\n";
        let sch = parse(src).unwrap();
        let n = to_netlist(&sch);
        let sch2 = parse(&n).unwrap();
        assert_eq!(sch.components.len(), sch2.components.len());
    }

    #[test]
    fn diode_params() {
        let src = "V1 in 0 DC 5\nR1 in d 1k\nD1 d 0 IS=1e-12 VT=25.85m\n.end\n";
        let sch = parse(src).unwrap();
        match &sch.components[2] {
            Component::Diode { is, vt, .. } => {
                assert!((is - 1e-12).abs() < 1e-20);
                assert!((vt - 0.02585).abs() < 1e-9);
            }
            _ => panic!("expected diode"),
        }
    }

    #[test]
    fn op_is_the_default_analysis_and_a_dc_sweep_is_reported_as_missing() {
        // `.op` asks for exactly what the tool does with no analysis flag, so it
        // must not be reported as unsupported; `.dc` is a sweep the engine does
        // not run and must say so instead of vanishing.
        let mut diags = Vec::new();
        let sch = parse_flat("V1 a 0 DC 1\nR1 a 0 1k\n.op\n.end\n", &mut diags).unwrap();
        assert_eq!(sch.components.len(), 2);
        assert!(diags.is_empty(), ".op must not be reported: {diags:?}");

        let mut diags = Vec::new();
        parse_flat("V1 a 0 DC 1\nR1 a 0 1k\n.dc V1 0 5 0.1\n.end\n", &mut diags).unwrap();
        assert!(
            diags
                .iter()
                .any(|d| d.contains(".dc") && d.contains("not implemented")),
            "{diags:?}"
        );
        assert!(
            !diags.iter().any(|d| d.contains("unsupported directive")),
            "{diags:?}"
        );
    }

    #[test]
    fn e_source_keyword_forms_are_rejected_with_a_diagnostic() {
        for form in ["E1 out 0 PWL(0 0 1m 1)", "E1 out 0 TABLE {V(in)} = (0,0)"] {
            let src = format!("V1 in 0 DC 1\nR1 out 0 1k\n{form}\n.end\n");
            let err = parse(&src).unwrap_err();
            assert!(
                err.contains("not implemented") && err.contains("VALUE={expr}"),
                "expected a named diagnostic for {form}, got: {err}"
            );
        }
    }

    #[test]
    fn sine_source_parses() {
        let src = "V1 in 0 DC 0 AC 0 WAVE SINE 0 4 50 0 0\nR1 out 0 1k\n.end\n";
        let sch = parse(src).unwrap();
        match &sch.components[0] {
            Component::VoltageSource { wave, .. } => {
                let expected = SourceWaveform::Sine {
                    vo: 0.0,
                    va: 4.0,
                    freq: 50.0,
                    td: 0.0,
                    theta: 0.0,
                };
                assert_eq!(wave, &expected);
            }
            _ => panic!("expected voltage source"),
        }
    }

    #[test]
    fn current_source_roundtrip() {
        let src = "I1 n 0 DC 1m AC 2 WAVE PULSE 0 1m 0 1n 1n 1 0\nC1 n 0 1u\n.end\n";
        let sch = parse(src).unwrap();
        match &sch.components[0] {
            Component::CurrentSource {
                dc, ac_mag, wave, ..
            } => {
                assert!((dc - 1e-3).abs() < 1e-15);
                assert!((ac_mag - 2.0).abs() < 1e-12);
                assert!(matches!(wave, SourceWaveform::Pulse { .. }));
            }
            _ => panic!("expected current source"),
        }
        // serialize -> parse must be stable
        let text = to_netlist(&sch);
        let sch2 = parse(&text).unwrap();
        assert_eq!(sch2.components.len(), 2);
    }

    #[test]
    fn current_controlled_sources_roundtrip() {
        let src = "V1 in 0 DC 1\nR1 in q 1k\nV2 q 0 DC 0\nF1 out 0 V2 10\nH1 h 0 V2 1000\n.end\n";
        let sch = parse(src).unwrap();
        assert!(matches!(&sch.components[3], Component::Cccs { sense, .. } if sense == "V2"));
        assert!(matches!(&sch.components[4], Component::Ccvs { sense, .. } if sense == "V2"));
        let text = to_netlist(&sch);
        let sch2 = parse(&text).unwrap();
        assert_eq!(sch2.components.len(), 5);
    }

    #[test]
    fn reference_prefix_not_doubled() {
        // Names already carry their kind letter; serialization must not add it
        // again (regression: `R1` used to serialize as `RR1`).
        let src = "R1 in 0 1k\nC1 in 0 1u\nV1 in 0 DC 5\n.end\n";
        let sch = parse(src).unwrap();
        let text = to_netlist(&sch);
        assert!(text.contains("R1 in 0"), "got:\n{text}");
        assert!(!text.contains("RR1"), "got:\n{text}");
        assert!(text.contains("C1 in 0"), "got:\n{text}");
        assert!(text.contains("V1 in 0"), "got:\n{text}");
    }

    #[test]
    fn net_names_with_spaces_roundtrip() {
        let mut s = Schematic::new();
        let a = s.net_index("HP Out");
        s.add(Component::Resistor {
            name: "R1".into(),
            n1: a,
            n2: 0,
            ohms: 1000.0,
        });
        let text = to_netlist(&s);
        assert!(
            !text.contains("HP Out"),
            "spaces must be sanitized:\n{text}"
        );
        let s2 = parse(&text).unwrap();
        let names: Vec<String> = s2.nets.iter().map(|n| n.name.clone()).collect();
        assert!(names.contains(&"HP_Out".to_string()), "{names:?}");
    }

    #[test]
    fn behavioural_param_and_roundtrip() {
        let text = "V1 in 0 DC 1\n\
R1 in out 1k\n\
.param gm=1m\n\
B1 out 0 I = gm*V(in)\n\
.end\n";
        let s = crate::netlist::parse(text).unwrap();
        let dc = crate::solver::solve_dc(&s).unwrap();
        let out = s.nets.iter().position(|n| n.name == "out").unwrap();
        // SPICE: gm*Vin is pulled out of `out`, so the 1 k load sits at
        // Vin - gm*R*Vin = 0 V (a virtual ground, the classic gm cell).
        assert!(
            dc.node_voltages[out].abs() < 1e-6,
            "Vout = {}",
            dc.node_voltages[out]
        );

        // serialization inlines the parameter and reparses to the same point
        let txt = crate::netlist::to_netlist(&s);
        assert!(txt.contains("B1 out 0 I = "), "{txt}");
        let s2 = crate::netlist::parse(&txt).unwrap();
        let dc2 = crate::solver::solve_dc(&s2).unwrap();
        let out2 = s2.nets.iter().position(|n| n.name == "out").unwrap();
        assert!(
            (dc2.node_voltages[out2] - dc.node_voltages[out]).abs() < 1e-9,
            "{txt}"
        );
    }

    #[test]
    fn behavioural_if_and_voltage_type() {
        // `if()` gate: I = 1m when V(in) > 0.5 V, else 0. SPICE pulls that
        // current out of `out`, so the 1 k load sees -1 V.
        let text = "V1 in 0 DC 1\n\
B1 out 0 I = if(V(in)>0.5, 1m, 0)\n\
R1 out 0 1k\n\
B2 ref 0 V = 2*V(in)\n\
.end\n";
        let s = crate::netlist::parse(text).unwrap();
        let dc = crate::solver::solve_dc(&s).unwrap();
        let out = s.nets.iter().position(|n| n.name == "out").unwrap();
        let r#ref = s.nets.iter().position(|n| n.name == "ref").unwrap();
        assert!(
            (dc.node_voltages[out] + 1.0).abs() < 1e-6,
            "Vout = {}",
            dc.node_voltages[out]
        );
        assert!(
            (dc.node_voltages[r#ref] - 2.0).abs() < 1e-6,
            "Vref = {}",
            dc.node_voltages[r#ref]
        );
    }

    #[test]
    fn q_and_model_parse_and_roundtrip() {
        let text = "* common emitter\n\
VCC cc 0 DC 10\n\
RC cc c 1k\n\
VBB b 0 DC 0.65 AC 1\n\
Q1 c b 0 BC847\n\
.model BC847 NPN(IS=1e-14 BF=200 BR=2)\n\
.end\n";
        let s = crate::netlist::parse(text).unwrap();
        let dc = crate::solver::solve_dc(&s).unwrap();
        let ci = s.nets.iter().position(|n| n.name == "c").unwrap();
        assert!(
            (dc.node_voltages[ci] - 9.1675).abs() < 2e-3,
            "Vc = {}",
            dc.node_voltages[ci]
        );
        // serialize -> parse -> same operating point
        let out = crate::netlist::to_netlist(&s);
        assert!(out.contains(".model"), "{out}");
        let s2 = crate::netlist::parse(&out).unwrap();
        let dc2 = crate::solver::solve_dc(&s2).unwrap();
        let ci2 = s2.nets.iter().position(|n| n.name == "c").unwrap();
        assert!(
            (dc2.node_voltages[ci2] - dc.node_voltages[ci]).abs() < 1e-9,
            "roundtrip"
        );
    }

    fn net(src: &str) -> Schematic {
        parse(src).expect("netlist must parse")
    }

    #[test]
    fn subcircuit_instances_do_not_share_internal_nets() {
        // The same subcircuit twice: internal node `mid` must not be shorted.
        let src = "V1 in 0 DC 10\n\
X1 in out div\n\
X2 in out2 div\n\
RL1 out 0 1k\n\
RL2 out2 0 2k\n\
.subckt div a b\n\
R1 a mid 1k\n\
R2 mid b 1k\n\
.ends\n";
        let s = net(src);
        assert_eq!(s.components.len(), 7, "{:?}", s.components);
        let mids: Vec<&String> = s
            .nets
            .iter()
            .map(|n| &n.name)
            .filter(|n| n.contains("mid"))
            .collect();
        assert_eq!(mids.len(), 2, "each instance needs its own mid: {mids:?}");
        let dc = crate::solver::solve_dc(&s).unwrap();
        let v = |n: &str| dc.node_voltages[s.nets.iter().position(|x| x.name == n).unwrap()];
        // series chain in -> 1k -> mid -> 1k -> out, then the load: 1k gives
        // 10*1/3 V, 2k gives 10*2/4 V. A shared `mid` would give 2.31/1.54 V.
        assert!((v("out") - 10.0 / 3.0).abs() < 1e-9, "out = {}", v("out"));
        assert!((v("out2") - 5.0).abs() < 1e-9, "out2 = {}", v("out2"));
    }

    #[test]
    fn subcircuit_parameters_and_defaults() {
        let src = "V1 in 0 DC 6\n\
X1 in out amp g=2\n\
X2 in out2 amp\n\
.subckt amp a b g=10\n\
E1 b 0 a 0 g\n\
RL b 0 1k\n\
.ends\n";
        let s = net(src);
        let dc = crate::solver::solve_dc(&s).unwrap();
        let v = |n: &str| dc.node_voltages[s.nets.iter().position(|x| x.name == n).unwrap()];
        assert!((v("out") - 12.0).abs() < 1e-6, "out = {}", v("out"));
        assert!((v("out2") - 60.0).abs() < 1e-6, "out2 = {}", v("out2"));
    }

    #[test]
    fn subcircuit_internal_model_is_namespaced() {
        // The same .model inside two instances must not collide.
        let src = "VCC vcc 0 DC 10\n\
VB b 0 DC 0.65\n\
X1 vcc c1 b amp\n\
X2 vcc c2 b amp\n\
.subckt amp vc out bb\n\
RC vc out 1k\n\
Q1 out bb 0 QMOD\n\
.model QMOD NPN(IS=1e-14 BF=100 BR=1)\n\
.ends\n";
        let loaded = load_text(src, None, &[]).unwrap();
        let s = &loaded.schematic;
        let models: Vec<String> = loaded
            .text
            .lines()
            .filter(|l| l.starts_with(".model"))
            .map(str::to_string)
            .collect();
        assert_eq!(models.len(), 2, "{models:?}");
        assert!(
            loaded.text.contains("QMOD__X1") && loaded.text.contains("Q1__X1"),
            "{}",
            loaded.text
        );
        let dc = crate::solver::solve_dc(&s).unwrap();
        let v = |n: &str| dc.node_voltages[s.nets.iter().position(|x| x.name == n).unwrap()];
        assert!(v("c1") < 9.5 && v("c1") > 9.0, "c1 = {}", v("c1"));
        assert!((v("c1") - v("c2")).abs() < 1e-12, "instances must match");
    }

    #[test]
    fn subcircuit_branch_and_node_refs_are_rewritten() {
        // `I(Vsense)` and `V(mid)` inside a body must follow the instance scope.
        let src = "V1 in 0 DC 1\n\
R1 in n 1k\n\
X1 out 0 n sense\n\
.subckt sense o b sn\n\
Vsense sn 0 DC 0\n\
Rmid o b 1k\n\
B1 o b I = I(Vsense)\n\
.ends\n";
        let loaded = load_text(src, None, &[]).unwrap();
        let s = &loaded.schematic;
        assert!(loaded.text.contains("I(Vsense__X1)"), "{}", loaded.text);
        let dc = crate::solver::solve_dc(&s).unwrap();
        let out = s.nets.iter().position(|n| n.name == "out").unwrap();
        // I(Vsense) = 1 mA through R1; SPICE pulls that out of `o`, so the
        // 1 k `Rmid` sits at -1 V.
        assert!(
            (dc.node_voltages[out] + 1.0).abs() < 1e-6,
            "out = {}",
            dc.node_voltages[out]
        );
    }

    #[test]
    fn nested_subcircuits_expand() {
        let src = "V1 in 0 DC 4\n\
X1 in out stack\n\
.subckt stack a b\n\
X2 a mid inv\n\
R1 mid b 1k\n\
.ends\n\
.subckt inv p n\n\
E1 n 0 p 0 -1\n\
.ends\n";
        let s = net(src);
        assert_eq!(s.components.len(), 3, "{:?}", s.components);
        let dc = crate::solver::solve_dc(&s).unwrap();
        let out = s.nets.iter().position(|n| n.name == "out").unwrap();
        assert!(
            (dc.node_voltages[out] + 4.0).abs() < 1e-9,
            "out = {}",
            dc.node_voltages[out]
        );
    }

    #[test]
    fn recursive_subcircuit_is_rejected() {
        let src = "X1 a b loop\n\
.subckt loop p n\n\
X2 p n loop\n\
.ends\n";
        let err = parse(src).unwrap_err();
        assert!(err.contains("recursive"), "{err}");
    }

    #[test]
    fn unterminated_subcircuit_is_rejected() {
        let err = parse("X1 a b half\n.subckt half p n\nR1 p n 1k\n").unwrap_err();
        assert!(err.contains("unterminated"), "{err}");
    }

    #[test]
    fn unknown_subcircuit_is_rejected() {
        let err = parse("X1 a b nope\n").unwrap_err();
        assert!(err.contains("unknown subcircuit"), "{err}");
    }

    #[test]
    fn plus_continuations_are_joined() {
        let src = "V1 in 0 DC 5\nR1 in out\n+ 1k\nC1 out 0\n+ 1u\n.end\n";
        let s = net(src);
        assert_eq!(s.components.len(), 3, "{:?}", s.components);
    }

    #[test]
    fn include_and_lib_sections_are_resolved() {
        let dir = std::env::temp_dir().join(format!("schemkit-netlib-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let models = dir.join("models.lib");
        std::fs::write(
            &models,
            ".lib fast\n.model FAST NPN(IS=1e-14 BF=400 BR=2)\n.endl\n\
.lib slow\n.model SLOW NPN(IS=1e-15 BF=50 BR=1)\n.endl\n",
        )
        .unwrap();
        let top = dir.join("amp.cir");
        std::fs::write(
            &top,
            "VCC vcc 0 DC 10\nVB b 0 DC 0.7\n.lib models.lib fast\nX1 vcc c amp\n\
.subckt amp vc out\nRC vc out 1k\nQ1 out b 0 QMOD\n.model QMOD NPN(IS=1e-14 BF=100 BR=1)\n.ends\n",
        )
        .unwrap();

        let loaded = load_file(&top, &[]).unwrap();
        let dc = crate::solver::solve_dc(&loaded.schematic).unwrap();
        let c = loaded
            .schematic
            .nets
            .iter()
            .position(|n| n.name == "c")
            .unwrap();
        assert!(
            dc.node_voltages[c] < 10.0,
            "collector must load: {}",
            dc.node_voltages[c]
        );
        assert!(
            !loaded.diagnostics.iter().any(|d| d.contains("unsupported")),
            "{:?}",
            loaded.diagnostics
        );

        // Wrong section name is an error naming what is available.
        let bad = dir.join("bad.cir");
        std::fs::write(&bad, ".lib models.lib nope\n.end\n").unwrap();
        let err = load_file(&bad, &[]).unwrap_err();
        assert!(err.contains("not found") && err.contains("fast"), "{err}");

        // Search paths let a deck find libraries that live next to it.
        let elsewhere = dir.join("sub").join("deck.cir");
        std::fs::create_dir_all(elsewhere.parent().unwrap()).unwrap();
        std::fs::write(&elsewhere, ".include models.lib\nR1 a 0 1k\n.end\n").unwrap();
        let err = load_file(&elsewhere, &[]).unwrap_err();
        assert!(err.contains("include not found"), "{err}");
        let ok = load_file(&elsewhere, &[dir.clone()]).unwrap();
        assert_eq!(ok.schematic.components.len(), 1);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn include_cycles_are_rejected() {
        let dir = std::env::temp_dir().join(format!("schemkit-netcyc-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.cir"), ".include b.cir\nR1 a 0 1k\n").unwrap();
        std::fs::write(dir.join("b.cir"), ".include a.cir\nR2 b 0 1k\n").unwrap();
        let err = load_file(&dir.join("a.cir"), &[]).unwrap_err();
        assert!(err.contains("cycle"), "{err}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn microcap_container_is_unwrapped() {
        let dir = std::env::temp_dir().join(format!("schemkit-mccir-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let deck = dir.join("stage.cir");
        std::fs::write(
            &deck,
            "[Main]\nFileType=CIR\nVersion=9.00\nProgram=Micro-Cap\n\
[shapedef]\nName=Resistor\n\
[Text Area]\nSection=0\nPage=1\nFont=Height=-15,Color=#000080\nLen=40\n\
* a comment\n\
V1 in 0 DC 5\n\
R1 in out 1k\n\
Some annotation text\n\
R2 out 0 2k\n\
[Text Area]\nPage=2\nLen=0\n\
[APage]\nXAxisGrids=True\n\
[Text Area]\nPage=3\nText=.model DFAST D(IS=1e-12)\n\
",
        )
        .unwrap();
        let loaded = load_file(&deck, &[]).unwrap();
        assert_eq!(
            loaded.schematic.components.len(),
            3,
            "{:?}",
            loaded.schematic.components
        );
        let dc = crate::solver::solve_dc(&loaded.schematic).unwrap();
        let out = loaded
            .schematic
            .nets
            .iter()
            .position(|n| n.name == "out")
            .unwrap();
        assert!(
            (dc.node_voltages[out] - 5.0 * 2.0 / 3.0).abs() < 1e-9,
            "out = {}",
            dc.node_voltages[out]
        );
        assert!(!loaded.text.contains("annotation"), "{}", loaded.text);
        assert!(!loaded.text.contains("XAxisGrids"), "{}", loaded.text);
        assert!(loaded.text.contains(".model DFAST"), "{}", loaded.text);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn microcap_schematic_without_netlist_is_reported() {
        let dir = std::env::temp_dir().join(format!("schemkit-mcsch-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("drawn.cir");
        std::fs::write(
            &f,
            "[Main]\nFileType=CIR\n[Comp]\nName=Resistor\n[Comp]\nName=Resistor\n",
        )
        .unwrap();
        let err = load_file(&f, &[]).unwrap_err();
        assert!(err.contains("export a SPICE netlist"), "{err}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn semicolon_lines_are_comments() {
        let s = net("; annotation section\nR1 a 0 1k\nV1 a 0 DC 1\n");
        assert_eq!(s.components.len(), 2, "{:?}", s.components);
    }

    #[test]
    fn two_sections_of_one_library_both_load() {
        // `.lib f fast` and `.lib f slow` must not be deduplicated: the entry is
        // part of the identity, not the path.
        let dir = std::env::temp_dir().join(format!("schemkit-lib2-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("m.lib"),
            ".lib fast\n.model FAST NPN(IS=1e-14 BF=400 BR=2)\n.endl\n.lib slow\n.model SLOW NPN(IS=1e-15 BF=50 BR=1)\n.endl\n",
        )
        .unwrap();
        let deck = dir.join("d.cir");
        std::fs::write(
            &deck,
            ".lib m.lib fast\n.lib m.lib slow\nV1 a 0 DC 1\nQ1 a 0 0 FAST\nQ2 a 0 0 SLOW\n",
        )
        .unwrap();
        let loaded = load_file(&deck, &[]).unwrap();
        assert!(loaded.text.contains("FAST"), "{}", loaded.text);
        assert!(loaded.text.contains("SLOW"), "{}", loaded.text);
        let bf: Vec<f64> = loaded
            .schematic
            .components
            .iter()
            .filter_map(|c| match c {
                Component::Bjt { bf, .. } => Some(*bf),
                _ => None,
            })
            .collect();
        assert_eq!(bf.len(), 2, "{bf:?}");
        assert!(bf.iter().any(|b| (*b - 400.0).abs() < 1e-9), "{bf:?}");
        assert!(bf.iter().any(|b| (*b - 50.0).abs() < 1e-9), "{bf:?}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn library_section_may_contain_a_subcircuit() {
        // `.ends` closes the nested .subckt; only `.endl` closes the section.
        let dir = std::env::temp_dir().join(format!("schemkit-lib3-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("m.lib"),
            ".lib section\n.subckt amp a b\nE1 b 0 a 0 -2\nR9 a 0 1meg\n.ends\n.endl\n",
        )
        .unwrap();
        let deck = dir.join("d.cir");
        std::fs::write(
            &deck,
            ".lib m.lib section\nV1 a 0 DC 3\nX1 a b amp\nR1 b 0 1k\n",
        )
        .unwrap();
        let loaded = load_file(&deck, &[]).unwrap();
        let dc = crate::solver::solve_dc(&loaded.schematic).unwrap();
        let b = loaded
            .schematic
            .nets
            .iter()
            .position(|n| n.name == "b")
            .unwrap();
        assert!(
            (dc.node_voltages[b] + 6.0).abs() < 1e-6,
            "b = {}",
            dc.node_voltages[b]
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn missing_source_value_is_an_error_not_a_panic() {
        assert!(parse("V1 a 0 DC\n.end\n").is_err());
        assert!(parse("I1 a 0 DC\n.end\n").is_err());
    }

    #[test]
    fn parameter_assignment_tolerates_spaces() {
        let s = net("V1 in 0 DC 5\nR1 in 0\n+ r\n.param r = 1k\n.end\n");
        let dc = crate::solver::solve_dc(&s).unwrap();
        assert!(
            (dc.source_currents[0] + 5e-3).abs() < 1e-9,
            "I = {}",
            dc.source_currents[0]
        );
    }

    #[test]
    fn node_named_like_the_subcircuit_is_not_mistaken_for_it() {
        // The subcircuit name is the last non-parameter token, not the first
        // token that happens to match a definition.
        let s =
            net("V1 amp 0 DC 4\nX1 amp out amp g = 2\n.subckt amp a b g=1\nE1 b 0 a 0 g\n.ends\n");
        let dc = crate::solver::solve_dc(&s).unwrap();
        let out = s.nets.iter().position(|n| n.name == "out").unwrap();
        assert!(
            (dc.node_voltages[out] - 8.0).abs() < 1e-6,
            "out = {}",
            dc.node_voltages[out]
        );
    }

    #[test]
    fn inline_semicolon_comment_is_ignored() {
        let s = net("V1 in 0 DC 1\nB1 out 0 I = 0.001*V(in) ; gm stage\nR1 out 0 1k\n");
        let dc = crate::solver::solve_dc(&s).unwrap();
        let out = s.nets.iter().position(|n| n.name == "out").unwrap();
        assert!(
            (dc.node_voltages[out] + 1.0).abs() < 1e-6,
            "out = {}",
            dc.node_voltages[out]
        );
    }

    #[test]
    fn end_directive_stops_parsing() {
        let s = net("R1 a 0 1k\n.end\nR2 a 0 2k\n");
        assert_eq!(s.components.len(), 1, "{:?}", s.components);
    }

    #[test]
    fn global_nets_and_expression_only_nets_are_instance_scoped() {
        // `vdd` is global (shared), `mid` is local but only appears inside V().
        let src = "V1 in 0 DC 1\nVCC vdd 0 DC 5\n\
X1 a 0 cell\nX2 b 0 cell\n\
R1 a vdd 1k\nR2 b vdd 1k\n\
.subckt cell p n\nRmid p n 1k\n\
B1 p n I = 0.001*V(mid)\nRmid2 mid n 1k\n.ends\n";
        let loaded = load_text(src, None, &[]).unwrap();
        assert!(
            loaded.text.contains("V(vdd)") || loaded.text.contains("vdd"),
            "{}",
            loaded.text
        );
        let dc = crate::solver::solve_dc(&loaded.schematic).unwrap();
        let v = |n: &str| {
            dc.node_voltages[loaded
                .schematic
                .nets
                .iter()
                .position(|x| x.name == n)
                .unwrap()]
        };
        let mids: Vec<&String> = loaded
            .schematic
            .nets
            .iter()
            .map(|x| &x.name)
            .filter(|x| x.contains("mid"))
            .collect();
        assert!(
            mids.len() >= 2,
            "internal nodes must be per instance: {mids:?}"
        );
        assert!(
            !loaded
                .schematic
                .nets
                .iter()
                .any(|n| n.name.contains("vdd__")),
            "vdd must stay global"
        );
        // The two cells are identical and share the global rail, so their input
        // nodes must land on the same voltage.
        assert!(
            (v("a") - v("b")).abs() < 1e-9,
            "a = {}, b = {}",
            v("a"),
            v("b")
        );
        assert!(
            v("a") > 0.0 && v("a") < 5.0,
            "the cell must load the global rail: a = {}",
            v("a")
        );
    }

    #[test]
    fn include_with_legacy_encoding_loads() {
        let dir = std::env::temp_dir().join(format!("schemkit-enc-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // CP1252 byte 0xE9 ("é") inside a comment must not break the include.
        let mut inc = b"* comment with e\xE9 accent\nR9 a 0 3k\n".to_vec();
        inc[20] = 0xE9;
        std::fs::write(dir.join("inc.cir"), inc).unwrap();
        let deck = dir.join("d.cir");
        std::fs::write(&deck, ".include inc.cir\nV1 a 0 DC 3\n").unwrap();
        let loaded = load_file(&deck, &[]).unwrap();
        assert_eq!(
            loaded.schematic.components.len(),
            2,
            "{:?}",
            loaded.schematic.components
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn native_deck_keeps_continuation_lines() {
        let dir = std::env::temp_dir().join(format!("schemkit-mccont-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            &dir.join("d.cir"),
            "[Main]\nFileType=CIR\n[Text Area]\nLen=99\nV1 a 0 DC 2\nR1 a 0\n+ 1k\n",
        )
        .unwrap();
        let loaded = load_file(&dir.join("d.cir"), &[]).unwrap();
        assert_eq!(
            loaded.schematic.components.len(),
            2,
            "{:?}",
            loaded.schematic.components
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn generated_net_name_collision_is_rejected() {
        // A top-level net already named like a generated one would be silently
        // shorted to the instance internals; the loader must refuse instead.
        let src = "Rtop a X1__mid 1k\n\
X1 a b div\n\
.subckt div p q\nR1 p mid 1k\nR2 mid q 1k\n.ends\n";
        let err = load_text(src, None, &[]).unwrap_err();
        assert!(err.contains("collides"), "{err}");
    }

    #[test]
    fn sanitized_net_names_stay_unique() {
        let mut s = Schematic::new();
        let a = s.net_index("A B");
        let b = s.net_index("A_B");
        s.add(Component::Resistor {
            name: "R1".into(),
            n1: a,
            n2: 0,
            ohms: 1.0,
        });
        s.add(Component::Resistor {
            name: "R2".into(),
            n1: b,
            n2: 0,
            ohms: 2.0,
        });
        let text = to_netlist(&s);
        let s2 = parse(&text).unwrap();
        assert_eq!(s2.components.len(), 2);
        let names: Vec<&str> = s2.nets.iter().map(|n| n.name.as_str()).collect();
        assert_eq!(
            names.iter().filter(|n| **n == "A_B").count(),
            1,
            "{names:?}"
        );
        assert!(names.contains(&"A_B_2"), "{names:?}");
    }

    #[test]
    fn global_nets_keep_one_spelling_across_hierarchy() {
        // `.global VDD` + a top-level `vdd` + `V(VDD)` inside a body must end up
        // as one net, not two.
        let src = "VCC VDD 0 DC 5\nX1 out 0 amp\nR1 out VDD 1k\n\
.global VDD\n\
.subckt amp o b\nRload o b 1k\nB1 o b I = 0.001*V(VDD)\n.ends\n";
        let loaded = load_text(src, None, &[]).unwrap();
        let vdd: Vec<&str> = loaded
            .schematic
            .nets
            .iter()
            .map(|n| n.name.as_str())
            .filter(|n| n.eq_ignore_ascii_case("vdd"))
            .collect();
        assert_eq!(vdd.len(), 1, "global net split: {vdd:?} ({})", loaded.text);
        let dc = crate::solver::solve_dc(&loaded.schematic).unwrap();
        let out = loaded
            .schematic
            .nets
            .iter()
            .position(|n| n.name == "out")
            .unwrap();
        assert!(
            dc.node_voltages[out] > 0.0,
            "global rail should feed the cell: {}",
            dc.node_voltages[out]
        );
    }

    #[test]
    fn unsupported_model_cards_are_reported_and_never_substituted() {
        // NMOS card: the type is recognized as unsupported, the card ignored and
        // the user told about it; a transistor that references it is an error.
        let mut diags = Vec::new();
        let r = parse_flat(
            "VCC cc 0 DC 5\nQ1 cc b 0 NJ\n.model NJ NJF(VTO=-2 BETA=1e-3)\n",
            &mut diags,
        );
        let err = r.unwrap_err();
        assert!(err.contains("not a supported NPN/PNP card"), "{err}");
        assert!(
            diags
                .iter()
                .any(|d| d.contains("NJF") && d.contains("not implemented")),
            "{diags:?}"
        );

        // Compact `NPN(...)` parameters must actually be read.
        let mut d2 = Vec::new();
        let s = parse_flat(
            "VCC cc 0 DC 5\nRC cc c 1k\nVBB b 0 DC 0.65\nQ1 c b 0 M\n.model M NPN(IS=1e-15 BF=123 BR=7)\n",
            &mut d2,
        )
        .unwrap();
        let bjt = s
            .components
            .iter()
            .find_map(|c| match c {
                Component::Bjt { bf, br, is, .. } => Some((*bf, *br, *is)),
                _ => None,
            })
            .expect("bjt");
        assert!((bjt.0 - 123.0).abs() < 1e-9, "BF = {}", bjt.0);
        assert!((bjt.1 - 7.0).abs() < 1e-9, "BR = {}", bjt.1);
        assert!((bjt.2 - 1e-15).abs() < 1e-24, "IS = {}", bjt.2);
        assert!(d2.is_empty(), "unexpected diagnostics: {d2:?}");
    }

    #[test]
    fn diode_model_card_is_applied_and_its_unknown_parameters_reported() {
        let mut diags = Vec::new();
        let sch = parse_flat(
            "V1 a 0 DC 1\nR1 a b 1k\nD1 b 0 DM\n.model DM D(IS=2.5n N=1.2 CJO=3p)\n",
            &mut diags,
        )
        .unwrap();
        let diode = sch
            .components
            .iter()
            .find_map(|c| match c {
                Component::Diode { is, vt, .. } => Some((*is, *vt)),
                _ => None,
            })
            .expect("a diode");
        assert!((diode.0 - 2.5e-9).abs() < 1e-18, "IS = {}", diode.0);
        // The engine's only knob is the thermal voltage, so N folds into it.
        assert!(
            (diode.1 - 1.2 * crate::solver::VT).abs() < 1e-12,
            "vt = {}",
            diode.1
        );
        assert!(
            diags
                .iter()
                .any(|d| d.contains("CJO") && d.contains("ignored")),
            "the unmodelled parameter must be reported: {diags:?}"
        );
        assert!(
            !diags
                .iter()
                .any(|d| d.contains("IS") || d.contains("ignored values: N")),
            "modelled parameters must not be reported: {diags:?}"
        );
    }

    #[test]
    fn a_source_may_carry_only_an_ac_value() {
        // SPICE allows `V1 n 0 AC 1` and `I1 d 0 AC 1m`: no DC level at all, so the
        // operating point is zero and only the small-signal answer is meaningful.
        // Reading "AC" as a DC value used to fail with "invalid number: ''".
        let mut diags = Vec::new();
        let sch = parse_flat(
            "V1 n 0 AC 1\nI1 m 0 AC 1m\nR1 n 0 1k\nR2 m 0 1k\n",
            &mut diags,
        )
        .unwrap();
        assert!(diags.is_empty(), "unexpected diagnostics: {diags:?}");
        let mut found = 0;
        for c in &sch.components {
            match c {
                Component::VoltageSource { dc, ac_mag, .. } => {
                    assert_eq!(*dc, 0.0);
                    assert_eq!(*ac_mag, 1.0);
                    found += 1;
                }
                Component::CurrentSource { dc, ac_mag, .. } => {
                    assert_eq!(*dc, 0.0);
                    assert_eq!(*ac_mag, 1e-3);
                    found += 1;
                }
                _ => {}
            }
        }
        assert_eq!(found, 2, "both sources must be there");
    }

    #[test]
    fn inline_mosfet_values_must_not_be_negative() {
        let deck = "V1 d 0 DC 1\nR1 d 0 1k\nM1 d g 0 0 NM RD=-5 IS=-1 CBD=-1n\n\
                    VG g 0 DC 2\n.model NM NMOS(LEVEL=1 VTH=1 KP=1e-4 IS=2e-13 CBD=2n RD=7)\n";
        let mut diags = Vec::new();
        let sch = parse_flat(deck, &mut diags).unwrap();
        let m = sch
            .components
            .iter()
            .find_map(|c| match c {
                Component::Mosfet { rd, bis, cbd, .. } => Some((*rd, *bis, *cbd)),
                _ => None,
            })
            .expect("a MOSFET");
        // The card's values survive; the inline ones are refused out loud.
        assert!(
            (m.0 - 7.0).abs() < 1e-12,
            "RD must fall back to the card, got {}",
            m.0
        );
        assert!(
            (m.1 - 2e-13).abs() < 1e-24,
            "IS must fall back to the card, got {e}",
            e = m.1
        );
        assert!(
            (m.2 - 2e-9).abs() < 1e-18,
            "CBD must fall back, got {e}",
            e = m.2
        );
        for want in ["inline RD", "inline IS", "inline CBD"] {
            assert!(
                diags.iter().any(|d| d.contains(want)),
                "no diagnostic about {want}: {diags:?}"
            );
        }
    }

    #[test]
    fn inline_diode_ideality_is_not_dropped_and_a_missing_card_is_loud() {
        let mut diags = Vec::new();
        let sch = parse_flat("V1 a 0 DC 1\nR1 a b 1k\nD1 b 0 N=2.05\n", &mut diags).unwrap();
        let vt = sch
            .components
            .iter()
            .find_map(|c| match c {
                Component::Diode { vt, .. } => Some(*vt),
                _ => None,
            })
            .expect("a diode");
        assert!((vt - 2.05 * crate::solver::VT).abs() < 1e-12, "vt = {vt}");
        assert!(diags.is_empty(), "unexpected diagnostics: {diags:?}");

        let mut diags = Vec::new();
        parse_flat("V1 a 0 DC 1\nR1 a b 1k\nD1 b 0 NOSUCH\n", &mut diags).unwrap();
        assert!(
            diags
                .iter()
                .any(|d| d.contains("NOSUCH") && d.contains("not found")),
            "{diags:?}"
        );
    }

    #[test]
    fn bjt_leakage_and_injection_parameters_survive_a_round_trip() {
        let deck = "VCC cc 0 DC 5\nVBB bb 0 DC 0.65\nRB bb b 10k\nRC cc c 1k\n\
Q1 c b 0 N\n.model N NPN(IS=1e-15 BF=180 ISE=1e-13 ISC=2e-14 IKF=0.05 IKR=0.02 NF=1.2 NR=1.05)\n";
        let first = load_text(deck, None, &[]).unwrap();
        assert!(first.diagnostics.is_empty(), "{:?}", first.diagnostics);
        let got = |sch: &Schematic| {
            sch.components
                .iter()
                .find_map(|c| match c {
                    Component::Bjt {
                        ise,
                        isc,
                        ikf,
                        ikr,
                        nf,
                        nr,
                        ..
                    } => Some((*ise, *isc, *ikf, *ikr, *nf, *nr)),
                    _ => None,
                })
                .expect("a BJT")
        };
        let before = got(&first.schematic);
        let want = (1e-13, 2e-14, 0.05, 0.02, 1.2, 1.05);
        let close = |a: (f64, f64, f64, f64, f64, f64), b: (f64, f64, f64, f64, f64, f64)| {
            [
                a.0 - b.0,
                a.1 - b.1,
                a.2 - b.2,
                a.3 - b.3,
                a.4 - b.4,
                a.5 - b.5,
            ]
            .iter()
            .all(|d| d.abs() <= b.0.abs().max(b.5.abs()) * 1e-12 + 1e-18)
        };
        assert!(close(before, want), "{before:?} != {want:?}");
        // The card must also come back through the serializer.
        let text = to_netlist(&first.schematic);
        let again = load_text(&text, None, &[]).unwrap();
        let after = got(&again.schematic);
        assert!(close(after, before), "{after:?} != {before:?}");
        // And the default card must not gain stray parameters.
        let plain = load_text(
            "VCC cc 0 DC 5\nQ1 cc b 0 N\nRB b 0 1k\n.model N NPN(IS=1e-14 BF=200)\n",
            None,
            &[],
        )
        .unwrap();
        assert_eq!(got(&plain.schematic), (0.0, 0.0, 0.0, 0.0, 1.0, 1.0));
    }

    #[test]
    fn a_bad_leakage_or_injection_parameter_discards_the_bjt_card() {
        for card in [
            "NPN(IS=1e-14 BF=200 IKF=-1)",
            "NPN(IS=1e-14 BF=200 ISE=-1e-12)",
            "NPN(IS=1e-14 BF=200 NF=0)",
            "NPN(IS=1e-14 BF=200 NR=-1)",
        ] {
            let mut diags = Vec::new();
            let err = parse_flat(
                &format!("VCC cc 0 DC 5\nRB b 0 1k\nQ1 cc b 0 N\n.model N {card}\n"),
                &mut diags,
            )
            .unwrap_err();
            assert!(
                err.contains("not a supported NPN/PNP card") && !diags.is_empty(),
                "{card}: {err} / {diags:?}"
            );
        }
    }

    #[test]
    fn a_bad_parameter_is_reported_once_by_the_parser_that_owns_the_card() {
        // The BJT parser must not audit a diode card, not even when the value is
        // unreadable: exactly one "unreadable" line, one "card ignored" line, and
        // the element-level "not found".
        let mut diags = Vec::new();
        parse_flat(
            "V1 a 0 DC 1\nD1 a 0 DB\n.model DB D(IS=1e-14 N=zzz)\n",
            &mut diags,
        )
        .unwrap();
        let unreadable = diags.iter().filter(|d| d.contains("unreadable")).count();
        assert_eq!(unreadable, 1, "{diags:?}");
        assert!(
            diags
                .iter()
                .filter(|d| d.contains("card ignored because a parameter could not be read"))
                .count()
                == 1,
            "{diags:?}"
        );
        assert!(
            diags
                .iter()
                .any(|d| d.contains("DB") && d.contains("not found")),
            "{diags:?}"
        );

        // The same for a MOSFET card, and an NPN card is not dropped by mistake.
        let mut diags = Vec::new();
        parse_flat(
            "V1 d 0 DC 2\nRD d e 1k\nVGG g 0 DC 3\nM1 e g 0 0 NM\n\
.model NM NMOS(LEVEL=1 VTO=1 KP=1e-3 W=zz)\n",
            &mut diags,
        )
        .unwrap_err();
        assert!(
            diags
                .iter()
                .any(|d| d.contains("NM") && d.contains("card ignored")),
            "{diags:?}"
        );
        let mut diags = Vec::new();
        let sch = parse_flat(
            "V1 c 0 DC 5\nRB b 0 1k\nQ1 c b 0 QN\n.model QN NPN(IS=1e-14 BF=200)\n",
            &mut diags,
        )
        .unwrap();
        assert!(diags.is_empty(), "{diags:?}");
        assert_eq!(sch.components.len(), 3);

        // A bad value in a transistor card is reported once, and the card is
        // dropped with a stated reason instead of being used half-read.
        let mut diags = Vec::new();
        let err = parse_flat(
            "V1 c 0 DC 5\nRB b 0 1k\nQ1 c b 0 QN\n.model QN NPN(IS=1e-14 BF=zz)\n",
            &mut diags,
        )
        .unwrap_err();
        assert!(err.contains("not a supported NPN/PNP card"), "{err}");
        assert_eq!(
            diags.iter().filter(|d| d.contains("unreadable")).count(),
            1,
            "{diags:?}"
        );
        assert!(
            diags.iter().any(|d| d.contains("QN")
                && d.contains("card ignored because a parameter could not be read")),
            "{diags:?}"
        );
    }

    #[test]
    fn model_cards_name_the_parameters_the_engine_does_not_model() {
        let mut diags = Vec::new();
        parse_flat(
            "Q1 c b 0 QN\nM1 d g 0 s NM\n.model QN NPN(IS=1e-14 BF=200 XTB=1.5 EG=1.11 M=0.5 VAF=50)\n\
.model NM NMOS(LEVEL=1 VTH=0.7 KP=3e-5 CJ=1p TOX=1e-8)\n",
            &mut diags,
        )
        .unwrap();
        let report = diags
            .iter()
            .find(|d| d.contains("QN"))
            .expect("the BJT card must be audited");
        for key in ["XTB", "EG", "M"] {
            assert!(report.contains(key), "{key} missing from {report}");
        }
        for key in ["BF", "IS", "VAF"] {
            assert!(!report.contains(key), "modelled {key} reported: {report}");
        }
        let mos = diags
            .iter()
            .find(|d| d.contains("NM"))
            .expect("the MOSFET card must be audited");
        for key in ["CJ", "TOX"] {
            assert!(mos.contains(key), "{key} missing from {mos}");
        }
        // The MOSFET parser owns LEVEL/VTH: the BJT parser must stay quiet.
        assert!(!mos.contains("VTH") && !mos.contains("LEVEL"), "{mos}");
        // A modelled parameter must never be listed: CBD is read.
        let mut with_bulk = Vec::new();
        parse_flat(
            "M1 d g 0 s NM\n.model NM NMOS(LEVEL=1 VTH=0.7 KP=3e-5 CBD=1p CBS=2p IS=1e-15 PB=0.9)\n",
            &mut with_bulk,
        )
        .unwrap();
        assert!(
            with_bulk.is_empty(),
            "CBD/CBS/IS/PB are modelled and must not be reported: {with_bulk:?}"
        );
        // The diode parser must not audit a card it does not own, and vice versa.
        let mut diags = Vec::new();
        parse_flat(
            "V1 a 0 DC 1\nD1 a 0 DM\n.model DM D(IS=1e-14)\n",
            &mut diags,
        )
        .unwrap();
        assert!(diags.is_empty(), "unexpected diagnostics: {diags:?}");
    }

    #[test]
    fn bjt_ohmic_parasitics_survive_a_netlist_round_trip() {
        let deck = "VCC cc 0 DC 5\nVBB bb 0 DC 0.7\nRB bb b 10k\nRC cc c 2.2k\n\
Q1 c b 0 N\n.model N NPN(IS=1e-14 BF=200 RB=1k RC=220 RE=47)\n";
        let first = load_text(deck, None, &[]).unwrap();
        assert!(first.diagnostics.is_empty(), "{:?}", first.diagnostics);
        let ohmic = first
            .schematic
            .components
            .iter()
            .find_map(|c| match c {
                Component::Bjt { rb, rc, re, .. } => Some((*rb, *rc, *re)),
                _ => None,
            })
            .expect("a BJT");
        assert_eq!(ohmic, (1000.0, 220.0, 47.0));
        let text = to_netlist(&first.schematic);
        assert!(
            text.contains("_RC") && text.contains("_RB") && text.contains("_RE"),
            "{text}"
        );
        let second = load_text(&text, None, &[]).unwrap();
        assert!(second.diagnostics.is_empty(), "{:?}", second.diagnostics);
        let a = crate::solver::solve_dc(&first.schematic).unwrap();
        let b = crate::solver::solve_dc(&second.schematic).unwrap();
        for (va, vb) in a.node_voltages.iter().zip(b.node_voltages.iter()) {
            assert!(
                (va - vb).abs() < 1e-9,
                "operating point moved: {va} vs {vb}"
            );
        }
    }

    #[test]
    fn negative_ohmic_parasitics_are_reported_and_the_card_ignored() {
        let mut diags = Vec::new();
        let s = parse_flat(
            "V1 a 0 DC 1\nR1 a b 1k\nQ1 b 0 0 M\n.model M NPN(RB=-1)\n",
            &mut diags,
        );
        assert!(s.is_err(), "a card with RB < 0 must not silently apply");
        assert!(diags.iter().any(|d| d.contains("RB/RC/RE")), "{diags:?}");
    }

    #[test]
    fn pwl_source_interpolates_between_its_points() {
        let deck = "V1 in 0 DC 0 WAVE PWL(0 0 1m 1 2m 0 3m 3)\nR1 in out 1k\nC1 out 0 1n\n";
        let loaded = load_text(deck, None, &[]).unwrap();
        assert!(loaded.diagnostics.is_empty(), "{:?}", loaded.diagnostics);
        let wave = loaded
            .schematic
            .components
            .iter()
            .find_map(|c| match c {
                Component::VoltageSource { wave, .. } => Some(wave.clone()),
                _ => None,
            })
            .expect("a voltage source");
        assert_eq!(wave.at(0.0), Some(0.0));
        assert_eq!(wave.at(0.5e-3), Some(0.5));
        assert_eq!(wave.at(1.0e-3), Some(1.0));
        assert_eq!(wave.at(1.5e-3), Some(0.5));
        assert_eq!(wave.at(2.5e-3), Some(1.5));
        assert_eq!(wave.at(9.0e-3), Some(3.0), "held after the last point");
        let text = to_netlist(&loaded.schematic);
        assert!(text.contains("WAVE PWL"), "{text}");
        let again = load_text(&text, None, &[]).unwrap();
        let wave2 = again
            .schematic
            .components
            .iter()
            .find_map(|c| match c {
                Component::VoltageSource { wave, .. } => Some(wave.clone()),
                _ => None,
            })
            .expect("a voltage source");
        assert_eq!(wave2.at(1.5e-3), Some(0.5));
    }

    #[test]
    fn pwl_needs_ordered_pairs() {
        let bad = "V1 in 0 DC 0 WAVE PWL(0 0 2m 1 1m 3)\nR1 in 0 1k\n";
        let loaded = load_text(bad, None, &[]);
        assert!(loaded.is_err(), "{loaded:?}");
        let odd = "V1 in 0 DC 0 WAVE PWL(0 0 1m)\nR1 in 0 1k\n";
        assert!(load_text(odd, None, &[]).is_err());
    }

    #[test]
    fn e_and_g_accept_value_expressions() {
        let deck = "V1 in 0 DC 2\nR1 in out 1k\nE1 amp 0 VALUE={V(in)*V(in)}\n\
R2 amp 0 1meg\nG1 cur 0 VALUE={V(in)*1m}\nR3 cur 0 1k\n";
        let mut loaded = load_text(deck, None, &[]).unwrap();
        assert!(loaded.diagnostics.is_empty(), "{:?}", loaded.diagnostics);
        let behavioral: Vec<_> = loaded
            .schematic
            .components
            .iter()
            .filter_map(|c| match c {
                Component::Behavioral { is_voltage, .. } => Some(*is_voltage),
                _ => None,
            })
            .collect();
        assert_eq!(behavioral, vec![true, false]);
        let dc = crate::solver::solve_dc(&loaded.schematic).unwrap();
        let amp = loaded.schematic.net_index("amp");
        let cur = loaded.schematic.net_index("cur");
        assert!(
            (dc.node_voltages[amp] - 4.0).abs() < 1e-9,
            "E: {}",
            dc.node_voltages[amp]
        );
        // SPICE: 2 V * 1m = 2 mA is pulled out of `cur` into the 1 k load.
        assert!(
            (dc.node_voltages[cur] + 2.0).abs() < 1e-9,
            "G: {}",
            dc.node_voltages[cur]
        );
    }

    #[test]
    fn source_without_ac_keyword_has_zero_ac_magnitude() {
        let s = parse("V1 a 0 DC 5\nV2 b 0 DC 0 AC 2\nR1 a 0 1k\nR2 b 0 1k\n").unwrap();
        let mags: Vec<f64> = s
            .components
            .iter()
            .filter_map(|c| match c {
                Component::VoltageSource { ac_mag, .. } => Some(*ac_mag),
                _ => None,
            })
            .collect();
        assert_eq!(mags, vec![0.0, 2.0]);
    }

    #[test]
    fn mosfet_ohmic_parasitics_survive_a_netlist_round_trip() {
        let deck = "VDD vdd 0 DC 5\nVG g 0 DC 3\nRL vdd d 10k\nM1 d g 0 0 NM\n\
.model NM NMOS(LEVEL=1 VTO=1 KP=1e-5 W=10u L=1u RD=50 RS=10)\n";
        let first = load_text(deck, None, &[]).unwrap();
        assert!(first.diagnostics.is_empty(), "{:?}", first.diagnostics);
        let text = to_netlist(&first.schematic);
        assert!(text.contains("_RD") && text.contains("_RS"), "{text}");
        let second = load_text(&text, None, &[]).unwrap();
        assert!(second.diagnostics.is_empty(), "{:?}", second.diagnostics);
        let a = crate::solver::solve_dc(&first.schematic).unwrap();
        let b = crate::solver::solve_dc(&second.schematic).unwrap();
        for (va, vb) in a.node_voltages.iter().zip(b.node_voltages.iter()) {
            assert!(
                (va - vb).abs() < 1e-9,
                "operating point moved: {va} vs {vb}"
            );
        }
    }

    #[test]
    fn mosfet_netlist_round_trips_through_its_model_card() {
        let deck = "VDD d 0 DC 5\nVG g 0 DC 2\nM1 d g 0 0 NM1\n.model NM1 NMOS(LEVEL=1 W=20u L=2u VTH=0.8 KP=5e-5 LAMBDA=0.02 GAMMA=0.4 PHI=0.6 CGS=1n CGD=0.5n)\n";
        let s = parse(deck).unwrap();
        let text = to_netlist(&s);
        assert!(text.contains(".model M1_model NMOS"), "{text}");
        let again = parse(&text).expect("emitted deck must re-parse");
        let (a, b) = (
            &s.components[2] as &Component,
            &again.components[2] as &Component,
        );
        match (a, b) {
            (
                Component::Mosfet {
                    nmos: n1,
                    vth: v1,
                    kp: k1,
                    w: w1,
                    ..
                },
                Component::Mosfet {
                    nmos: n2,
                    vth: v2,
                    kp: k2,
                    w: w2,
                    ..
                },
            ) => {
                assert_eq!(n1, n2);
                assert!((v1 - v2).abs() < 1e-12);
                assert!((k1 - k2).abs() < 1e-15);
                assert!((w1 - w2).abs() < 1e-15);
            }
            _ => panic!("expected MOSFETs"),
        }
    }

    #[test]
    fn unimplemented_directives_are_reported() {
        let mut diags = Vec::new();
        let r = parse_flat(
            "R1 a 0 1k\n.four 1k V(a)\n.temp 27\n.wibble 3\n.end\n",
            &mut diags,
        );
        assert!(r.is_ok(), "{:?}", r.err());
        assert!(diags.iter().any(|d| d.contains(".four")), "{diags:?}");
        assert!(diags.iter().any(|d| d.contains(".temp")), "{diags:?}");
        assert!(
            diags
                .iter()
                .any(|d| d.contains("unsupported") && d.contains(".wibble")),
            "{diags:?}"
        );
    }

    // -------------------------------------------------------------------
    // Regression tests for the 2026-09-29 netlist-frontend audit.
    // -------------------------------------------------------------------

    #[test]
    fn a_non_ascii_device_name_is_an_error_not_a_panic() {
        // A CP125x deck may carry any byte in a reference designator; slicing
        // the first byte panicked the whole process.
        for src in [
            "V1 a 0 DC 1\nÑ1 b 0 1k\n.end\n",
            "V1 a 0 DC 1\nµR1 b 0 1k\n",
        ] {
            let err = parse(src)
                .err()
                .unwrap_or_else(|| "expected an error".into());
            assert!(err.contains("unknown component"), "{src}: {err}");
        }
    }

    #[test]
    fn a_bare_spice_transient_spec_is_read_as_a_waveform_not_as_dc() {
        // `V1 in 0 DC 0 PULSE(...)` used to parse as a 0 V source, so a pulse
        // deck silently became a DC analysis. Since WB-02 (decision 02:Q-04 a)
        // both spellings are accepted, and the invariant is that the source
        // carries the waveform rather than the DC level.
        let src = "V1 in 0 DC 0 PULSE(0 1 1u 1n 1n 10u 20u)\nR1 in 0 1k\n.end\n";
        let s = parse(src).unwrap();
        assert!(
            matches!(
                s.components[0],
                Component::VoltageSource {
                    wave: SourceWaveform::Pulse { .. },
                    ..
                }
            ),
            "{:?}",
            s.components[0]
        );
        for form in ["SINE(0 1 1k)", "EXP(0 1 1u)", "SFFM(0 1 1k)"] {
            let line = format!("V1 in 0 DC 0 {form}\nR1 in 0 1k\n.end\n");
            let err = parse(&line)
                .err()
                .unwrap_or_else(|| panic!("{form} must be refused by arity, not accepted"));
            assert!(err.contains("needs"), "{form}: {err}");
        }
        // A complete waveform, bracketed or not, is a waveform — never the DC
        // level sitting next to it.
        for form in [
            "SINE(0 1 1k 0 0)",
            "PWL(0 0 1u 1)",
            "EXP(0 1 1u 1u 3u 1u)",
            "SFFM(0 1 1k 5 100)",
        ] {
            let line = format!("V1 in 0 DC 0 {form}\nR1 in 0 1k\n.end\n");
            let s = parse(&line).unwrap_or_else(|e| panic!("{form}: {e}"));
            assert!(
                !matches!(
                    s.components[0],
                    Component::VoltageSource {
                        wave: SourceWaveform::Dc,
                        ..
                    }
                ),
                "{form} was read as DC"
            );
        }
        // The supported spelling keeps working.
        let ok = "V1 in 0 DC 0 WAVE PULSE 0 1 1u 1n 1n 10u 20u\nR1 in 0 1k\n.end\n";
        assert_eq!(parse(ok).unwrap().components.len(), 2);
        // A token that is neither DC, AC nor a waveform is still refused by name.
        let junk = "V1 in 0 DC 0 SAWTOOTH(0 1 1k)\nR1 in 0 1k\n.end\n";
        let err = parse(junk).unwrap_err();
        assert!(err.contains("unsupported source option"), "{err}");
        assert!(err.contains("SAWTOOTH"), "{err}");
    }

    #[test]
    fn a_net_named_like_a_source_keyword_is_still_a_net() {
        for net in [
            "outvalue", "valuex", "myvalue", "polypoly", "xpoly", "table1", "pwlx",
        ] {
            let src = format!("V1 in 0 DC 2\nE1 {net} 0 in 0 3\nR1 {net} 0 1k\n.end\n");
            let s = parse(&src).unwrap_or_else(|e| panic!("{net}: {e}"));
            match &s.components[1] {
                Component::Vcvs { gain, .. } => assert_eq!(*gain, 3.0, "{net}"),
                other => panic!("{net}: expected a VCVS, got {other:?}"),
            }
        }
    }

    #[test]
    fn a_three_terminal_mosfet_is_read_with_and_without_a_bulk() {
        for line in [
            "M1 d g 0 NM",
            "M1 d g 0 NM W=10u L=1u",
            "M1 d g 0 0 NM",
            "M1 d g 0 bb NM W=10u",
        ] {
            let src = format!(
                "VDD d 0 DC 3\nVG g 0 DC 2\n{line}\nR1 d 0 10k\n\
                 .model NM NMOS(LEVEL=1 VTH=1 KP=1e-5)\n.end\n"
            );
            let s = parse(&src).unwrap_or_else(|e| panic!("{line}: {e}"));
            let m = s
                .components
                .iter()
                .find_map(|c| match c {
                    Component::Mosfet { w, l, .. } => Some((*w, *l)),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("{line}: no MOSFET"));
            let want_w = if line.contains("W=") { 1e-5 } else { 1e-4 };
            let want_l = if line.contains("L=") { 1e-6 } else { 1e-4 };
            assert!((m.0 - want_w).abs() < 1e-15, "{line}: W = {}", m.0);
            assert!((m.1 - want_l).abs() < 1e-18, "{line}: L = {}", m.1);
        }
        // A model that does not exist must say so by name.
        let err =
            parse("VDD d 0 DC 1\nM1 d g 0 NOSUCH\nVG g 0 DC 1\nR1 d 0 1k\n.end\n").unwrap_err();
        assert!(err.contains("NOSUCH"), "{err}");
    }

    #[test]
    fn a_three_terminal_mosfet_inside_a_subcircuit_keeps_its_model() {
        // `node_token_indices` used to assume four nodes, so the model token was
        // rewritten as if it were the bulk net and the card stopped resolving.
        for body in ["M1 dd gg ss NM", "M1 dd gg ss NM W=10u L=1u"] {
            let src = format!(
                "VDD d 0 DC 3\nVG g 0 DC 2\nX1 d g 0 amp\nR1 d 0 10k\n\
                 .subckt amp dd gg ss\n{body}\n\
                 .model NM NMOS(LEVEL=1 VTH=1 KP=1e-5)\n.ends\n.end\n"
            );
            let loaded = load_text(&src, None, &[]).unwrap_or_else(|e| panic!("{body}: {e}"));
            // A 3-terminal M has no bulk token, so the model name lands where
            // the bulk would be: it must still be the instance-scoped card, not
            // a generated net.
            assert!(
                loaded.text.contains("M1__X1 d g 0 NM__X1"),
                "{body}: {}",
                loaded.text
            );
            // The card is the instance-scoped one, so the device really is the
            // NMOS the body declared (VTH = 1) rather than an unresolved model.
            let m = loaded
                .schematic
                .components
                .iter()
                .find_map(|c| match c {
                    Component::Mosfet { vth, kp, .. } => Some((*vth, *kp)),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("{body}: no MOSFET"));
            assert!((m.0 - 1.0).abs() < 1e-12, "{body}: VTH = {}", m.0);
            assert!((m.1 - 1e-5).abs() < 1e-18, "{body}: KP = {}", m.1);
            // And the flat deck must be free of generated nets on the model line.
            assert!(
                !loaded.text.contains("M1__X1 d g 0 0 NM__X1") || body.contains("bb"),
                "{body}: {}",
                loaded.text
            );
        }
    }

    #[test]
    fn inline_mosfet_parameters_that_are_not_modelled_are_reported() {
        let mut diags = Vec::new();
        let deck = "VDD d 0 DC 3\nVG g 0 DC 2\nM1 d g 0 0 NM AD=10p NRD=5 TOX=1e-8\n\
                    R1 d 0 10k\n.model NM NMOS(LEVEL=1 VTH=1 KP=1e-5)\n";
        parse_flat(deck, &mut diags).unwrap();
        let report = diags
            .iter()
            .find(|d| d.contains("M1"))
            .unwrap_or_else(|| panic!("no diagnostic: {diags:?}"));
        for key in ["AD", "NRD", "TOX"] {
            assert!(report.contains(key), "{key} missing from {report}");
        }
    }

    #[test]
    fn an_unreadable_inline_parameter_is_reported() {
        let mut diags = Vec::new();
        let deck = "VDD d 0 DC 3\nVG g 0 DC 2\nM1 d g 0 0 NM W=1uu\nR1 d 0 10k\n\
                    .model NM NMOS(LEVEL=1 VTH=1 KP=1e-5)\n";
        parse_flat(deck, &mut diags).unwrap();
        assert!(
            diags
                .iter()
                .any(|d| d.contains("W=1uu") && d.contains("could not be read")),
            "{diags:?}"
        );
    }

    #[test]
    fn passives_report_multipliers_and_trailing_junk() {
        let mut diags = Vec::new();
        parse_flat(
            "V1 a 0 DC 1\nR1 a b 1k M=2\nR2 b 0 1k TC1=1e-3\nC1 a 0 1u M=3\nL1 a 0 1m M=4\n",
            &mut diags,
        )
        .unwrap();
        // R1(M), R2(TC1), C1(M), L1(M): one line per device.
        assert_eq!(
            diags
                .iter()
                .filter(|d| d.contains("not modelled, values ignored"))
                .count(),
            4,
            "{diags:?}"
        );
        assert!(
            diags.iter().any(|d| d.contains("TC1")),
            "TC1 must be named: {diags:?}"
        );
        let mut diags = Vec::new();
        parse_flat("V1 a 0 DC 1\nR1 a 0 1k junk\n", &mut diags).unwrap();
        assert!(
            diags
                .iter()
                .any(|d| d.contains("unexpected token") && d.contains("junk")),
            "{diags:?}"
        );
    }

    #[test]
    fn a_param_never_renames_a_net() {
        // The substitution was positional-blind: `.param mynet=5` turned the net
        // `mynet` into the net `5`, shorting two separate nodes.
        let src = "V1 in 0 DC 1\nR1 in mynet 1k\nR2 mynet 0 1k\n.param mynet=5\n";
        let loaded = load_text(src, None, &[]).unwrap();
        let names: Vec<&str> = loaded
            .schematic
            .nets
            .iter()
            .map(|n| n.name.as_str())
            .collect();
        assert!(names.contains(&"mynet"), "{names:?}");
        assert!(!names.contains(&"5"), "{names:?}");
        assert!(
            loaded
                .diagnostics
                .iter()
                .any(|d| d.contains("also a net name") && d.contains("mynet")),
            "{:?}",
            loaded.diagnostics
        );
        // The value position still substitutes.
        let s = parse("V1 in 0 DC 1\nR1 in 0 rl\nR2 in 0 1k\n.param rl=1k\n").unwrap();
        let v = |n: &Component| match n {
            Component::Resistor { ohms, .. } => *ohms,
            other => panic!("{other:?}"),
        };
        assert_eq!(v(&s.components[1]), 1000.0);
    }

    #[test]
    fn a_param_reference_is_resolved_in_the_value_slot_of_a_key_value_token() {
        // `W=wf` means "the formal wf"; the lookup used to be on the *key*, so a
        // parameter named `W` silently overwrote an explicit `W=1u`.
        let src = "VDD d 0 DC 3\nVG g 0 DC 2\nX1 d 0 amp wf=10u\nR1 d 0 10k\n\
                 .subckt amp dd bb wf=1u\nM1 dd bb dd NM W=wf L=1u\n\
                 .model NM NMOS(LEVEL=1 VTH=1 KP=1e-5)\n.ends\n.end\n";
        let loaded = load_text(src, None, &[]).unwrap();
        let w = loaded
            .schematic
            .components
            .iter()
            .find_map(|c| match c {
                Component::Mosfet { w, .. } => Some(*w),
                _ => None,
            })
            .expect("a MOSFET");
        assert!((w - 1e-5).abs() < 1e-18, "W = {w}");

        // A parameter that happens to be called `W` no longer overwrites W=1u.
        let s = parse(
            "VDD d 0 DC 3\nVG g 0 DC 2\nM1 d g 0 0 NM W=1u L=1u\nR1 d 0 10k\n\
             .param W=100u\n.model NM NMOS(LEVEL=1 VTH=1 KP=1e-5)\n",
        )
        .unwrap();
        let w = s
            .components
            .iter()
            .find_map(|c| match c {
                Component::Mosfet { w, .. } => Some(*w),
                _ => None,
            })
            .expect("a MOSFET");
        assert!((w - 1e-6).abs() < 1e-18, "W = {w}");
    }

    #[test]
    fn a_diode_card_tolerates_a_space_before_the_parenthesis() {
        for card in [
            ".model DM D(IS=2.5n N=1.2)",
            ".model DM D (IS=2.5n N=1.2)",
            ".model DM D ( IS=2.5n N=1.2 )",
            ".model DM DIODE (IS=2.5n N=1.2)",
        ] {
            let mut diags = Vec::new();
            let src = format!("V1 a 0 DC 1\nR1 a b 1k\nD1 b 0 DM\n{card}\n");
            let s = parse_flat(&src, &mut diags).unwrap();
            let (is, vt) = s
                .components
                .iter()
                .find_map(|c| match c {
                    Component::Diode { is, vt, .. } => Some((*is, *vt)),
                    _ => None,
                })
                .expect("a diode");
            assert!((is - 2.5e-9).abs() < 1e-18, "{card}: IS = {is}");
            assert!(
                (vt - 1.2 * crate::solver::VT).abs() < 1e-12,
                "{card}: VT = {vt}"
            );
            assert!(diags.is_empty(), "{card}: {diags:?}");
        }
    }

    #[test]
    fn a_sense_source_is_found_whatever_its_case() {
        // SPICE identifiers are case-insensitive, so a deck that writes the
        // source `Vsense` and senses `VSENSE` must work.
        let src = "V1 a 0 DC 1\nR1 a q 1k\nVsense q 0 DC 0\nF1 d 0 VSENSE 10\n\
                   H1 h 0 vSENSE 1000\nB1 b 0 I = 1*I(Vsense)\n\
                   R2 d 0 1k\nR3 h 0 1k\nR4 b 0 1k\n";
        let s = load_text(src, None, &[]).unwrap().schematic;
        let sense = |n: &Component| match n {
            Component::Cccs { sense, .. } | Component::Ccvs { sense, .. } => sense.clone(),
            other => panic!("{other:?}"),
        };
        assert_eq!(sense(&s.components[3]), "Vsense");
        assert_eq!(sense(&s.components[4]), "Vsense");
        let dc = crate::solver::solve_dc(&s).unwrap();
        let v = |name: &str| {
            dc.node_voltages[s
                .nets
                .iter()
                .position(|n| n.name == name)
                .unwrap_or_else(|| panic!("net {name}"))]
        };
        // SPICE pulls the sense current out of the load node.
        // 1 mA runs a -> q -> Vsense, so I(Vsense) = +1 mA (into the + pin).
        // F draws 10 mA out of the load node, H drives +1 V across it, and the
        // 1x B source pushes 1 mA out of `b` — all negative, all found.
        assert!((v("d") + 10.0).abs() < 1e-6, "d = {}", v("d"));
        assert!((v("h") - 1.0).abs() < 1e-6, "h = {}", v("h"));
        assert!((v("b") + 1.0).abs() < 1e-6, "b = {}", v("b"));
    }

    #[test]
    fn func_is_reported_as_recognised_but_not_implemented() {
        let mut diags = Vec::new();
        let r = parse_flat(
            ".func sq(x)={x*x}\nV1 a 0 DC 1\nR1 a 0 1k\n.end\n",
            &mut diags,
        );
        assert!(r.is_ok());
        assert!(
            diags
                .iter()
                .any(|d| d.contains(".func") && d.contains("not implemented")),
            "{diags:?}"
        );
    }
}

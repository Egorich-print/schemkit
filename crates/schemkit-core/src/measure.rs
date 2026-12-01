//! Post-processing: `.meas` statements, spectral analysis (FFT/PSD) and
//! band slopes, so a design can be checked from the command line instead of
//! exporting data into a script.
//!
//! Supported `.meas` forms (case-insensitive):
//!
//! ```text
//! .meas tran <name> MAX|MIN|AVG|RMS|PP V(<node>[,<node>])   [FROM=<t> TO=<t>]
//! .meas tran <name> INTEGRATE V(<node>)             [FROM=<t> TO=<t>]  [V*s]
//! .meas tran <name> WHEN  V(out)=0.5 [RISE|FALL] [TD=<t>] [AT=<t>]
//! .meas tran <name> FIND-AT V(out)=0.5 [RISE|FALL]             [FROM=<t> TO=<t>]
//! .meas tran <name> TRIG  V(out)=0.1 [RISE] TARG V(out)=0.9 [RISE]
//! .meas <ana> <name> PARAM='<expr>'
//! .meas <ana> <name> ASSERT <expr> [ERROR="message"]
//! .meas ac   <name> MAX|MIN vdb(out)          (vm/vp/vdb signals)
//! .meas ac   <name> SLOPE vdb(out) FROM <f1> TO <f2>     [dB/octave]
//! ```
//!
//! Every form except `PARAM`/`ASSERT` takes an optional `FROM=`/`TO=` window
//! ([`Window`]); it is written `FROM=<t> TO=<t>` in the units of the analysis
//! axis — seconds for `tran`, hertz for `ac` — and both ends are inclusive.
//! `SLOPE` carries its own frequency band, so it takes `FROM f1 TO f2` instead.
//!
//! `PARAM`/`ASSERT` compute from the measurements taken **before** them in the
//! deck (`vmax*2`, `vmax < 2.5`), never from the samples: `V()`/`I()` inside
//! them is refused with a message saying so, because an expression over a
//! record would have to pick a sample index the deck never states.
//!
//! Every result carries its unit ([`MeasResult::unit`]), because a bare number
//! in a report cannot be told apart from a crossing time in seconds and a
//! magnitude in dB.
//!
//! Deliberately **not** supported (each one is rejected with a named error, not
//! silently ignored): `TD=` inside `TRIG`/`TARG`, the SPICE3 occurrence counts
//! `RISE=`/`FALL=`, `.meas dc`, and `FIND`/`WHEN` written with `AT=` as the
//! *level* (`FIND V(out) AT=2.5` — the level is written `V(out)=2.5` here). A
//! deck that uses one of them fails the whole measurement set, so the numbers
//! that are printed are the numbers the tool actually computed.
//!
//! A transient record can also be turned into a one-sided PSD
//! ([`psd`]) whose band slope ([`spectral_slope`]) says whether the signal is
//! white (~0 dB/dec), pink (~-10 dB/dec) or red (~-20 dB/dec).

use crate::complex::Cx;
use crate::unit::parse_value;

/// Ответ узла ниже этого уровня считается отсутствующим, а не измеренным нулём.
/// Один источник истины для CSV/JSON/plot/UI; см. WA-02.
pub const DB_FLOOR_DB: f64 = -600.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Analysis {
    Tran,
    Ac,
    Dc,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stat {
    Max,
    Min,
    Avg,
    Rms,
    Pp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    Rise,
    Fall,
    Any,
}

impl Edge {
    /// Name of the edge for a message, so a failure says which crossing was
    /// looked for.
    fn named(self) -> &'static str {
        match self {
            Edge::Rise => "rising",
            Edge::Fall => "falling",
            Edge::Any => "either-direction",
        }
    }
}

/// The `FROM=`/`TO=` window of a `.meas` line: which part of the record the
/// measurement is taken over.
///
/// Values are in the units of the analysis axis — seconds for `tran`, hertz for
/// `ac` — and both ends are inclusive and optional. [`Window::FULL`] is what a
/// line without `FROM=`/`TO=` asks for.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Window {
    pub from: Option<f64>,
    pub to: Option<f64>,
}

impl Window {
    pub const FULL: Window = Window {
        from: None,
        to: None,
    };

    fn is_full(self) -> bool {
        self.from.is_none() && self.to.is_none()
    }
}

/// Which trace a measurement reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SigKind {
    /// Node voltage (magnitude for AC).
    V,
    /// AC magnitude.
    Vm,
    /// AC magnitude in dB.
    Vdb,
    /// AC phase in degrees.
    Vp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Signal {
    pub kind: SigKind,
    pub a: usize,
    pub b: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Op {
    /// MAX / MIN / AVG / RMS / PP of a trace.
    Stat(Stat),
    /// First crossing of `level` (optionally after `td`).
    When {
        level: f64,
        edge: Edge,
        td: Option<f64>,
        /// `AT=<t>`: the crossing *nearest* this time instead of the first one.
        at: Option<f64>,
    },
    /// Time difference between two crossings (e.g. rise time).
    TrigTarg {
        trig: (f64, Edge),
        targ: (f64, Edge),
    },
    /// AC: dB per octave between two frequencies.
    Slope { from: f64, to: f64 },
    /// Area under the trace over the window (trapezoidal).
    Integral,
    /// The moment the trace crosses `level` (`.meas … FIND-AT V(out)=x`).
    FindAt { level: f64, edge: Edge },
    /// Value of an expression over the measurements taken before this one.
    Param { expr: String },
    /// The same expression read as a condition: `0`/`1`, and `0` fails the
    /// measurement with `message`.
    Assert {
        expr: String,
        message: Option<String>,
    },
}

#[derive(Debug, Clone)]
pub struct MeasSpec {
    pub analysis: Analysis,
    pub name: String,
    pub signal: Signal,
    pub op: Op,
    /// Physical unit of the value this spec produces.
    pub unit: &'static str,
    /// Part of the record the measurement is taken over.
    pub window: Window,
}

/// Unit of a `.meas` result: crossings, `FIND-AT` and TRIG/TARG give seconds, an
/// AC slope is dB per octave, `INTEGRATE` is volt-seconds, `PARAM`/`ASSERT` are
/// dimensionless and everything else follows the signal kind.
fn unit_of(signal: &Signal, op: &Op) -> &'static str {
    match op {
        Op::When { .. } | Op::TrigTarg { .. } | Op::FindAt { .. } => "s",
        Op::Slope { .. } => "dB/oct",
        Op::Integral => "V*s",
        // The unit of an expression is whatever it computes; `1` says "a plain
        // number" instead of borrowing the unit of some signal.
        Op::Param { .. } | Op::Assert { .. } => "1",
        Op::Stat(_) => match signal.kind {
            SigKind::Vdb => "dB",
            SigKind::Vp => "deg",
            SigKind::V | SigKind::Vm => "V",
        },
    }
}

#[derive(Debug, Clone)]
pub struct MeasResult {
    pub name: String,
    pub value: f64,
    /// `false` when the measurement could not be taken (e.g. no crossing).
    pub ok: bool,
    pub error: Option<String>,
    /// Physical unit of `value`, so a report never shows a bare number.
    pub unit: &'static str,
}

impl MeasResult {
    fn ok(spec: &MeasSpec, value: f64) -> Self {
        MeasResult {
            name: spec.name.clone(),
            value,
            ok: true,
            error: None,
            unit: spec.unit,
        }
    }

    fn err(spec: &MeasSpec, error: impl Into<String>) -> Self {
        MeasResult {
            name: spec.name.clone(),
            value: 0.0,
            ok: false,
            error: Some(error.into()),
            unit: spec.unit,
        }
    }

    /// The signal was there but carried no value (a node with no AC response):
    /// the measurement is *absent*, not wrong, and must not be reported as a
    /// measured zero. `NaN` survives a JSON round-trip as `null`, so no export
    /// can turn it back into a number.
    fn absent(spec: &MeasSpec, reason: impl Into<String>) -> Self {
        MeasResult {
            name: spec.name.clone(),
            value: f64::NAN,
            ok: false,
            error: Some(reason.into()),
            unit: spec.unit,
        }
    }
}

fn find_net(names: &[&str], name: &str) -> Option<usize> {
    names.iter().position(|n| *n == name)
}

fn parse_signal(tok: &str, names: &[&str]) -> Result<Signal, String> {
    let t = tok.trim();
    let open = t
        .find('(')
        .ok_or_else(|| format!("unsupported signal '{tok}'"))?;
    if !t.ends_with(')') {
        return Err(format!("malformed signal '{tok}'"));
    }
    let (name, inner) = t.split_at(open);
    let inner = &inner[1..inner.len() - 1];
    let kind = match name.to_ascii_uppercase().as_str() {
        "VDB" => SigKind::Vdb,
        "VM" => SigKind::Vm,
        "VP" => SigKind::Vp,
        "V" => SigKind::V,
        _ => return Err(format!("unsupported signal '{tok}'")),
    };
    let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
    if parts.is_empty() || parts.len() > 2 || parts.iter().any(|part| part.is_empty()) {
        return Err(format!("signal needs one or two nodes: '{tok}'"));
    }
    let a = find_net(names, parts[0]).ok_or_else(|| format!("unknown node '{}'", parts[0]))?;
    let b = if parts.len() == 1 {
        find_net(names, "0").ok_or_else(|| "missing ground node '0'".to_string())?
    } else {
        find_net(names, parts[1]).ok_or_else(|| format!("unknown node '{}'", parts[1]))?
    };
    Ok(Signal { kind, a, b })
}

fn parse_edge(tok: &str) -> Result<Option<Edge>, String> {
    let upper = tok.to_ascii_uppercase();
    if upper.starts_with("TD=") {
        return Err(format!(
            "TD= is not supported in TRIG/TARG (SPICE TD= is only accepted after WHEN): '{tok}'"
        ));
    }
    if upper.starts_with("RISE=") || upper.starts_with("FALL=") {
        return Err(format!(
            "occurrence counts (RISE=/FALL=) are not supported, write plain RISE or FALL: '{tok}'"
        ));
    }
    match upper.as_str() {
        "FALL" | "FALLING" => Ok(Some(Edge::Fall)),
        "RISE" | "RISING" => Ok(Some(Edge::Rise)),
        _ => Err(format!("unsupported crossing qualifier '{tok}'")),
    }
}

/// `KEY=` prefix of a `.meas` token, matched case-insensitively.
///
/// Returns the value with the `=` removed, or `None` when the token is not
/// `key=…`. Slicing goes through `as_bytes` so a multi-byte character in a net
/// name can never split a UTF-8 sequence.
fn strip_key<'a>(tok: &'a str, key: &str) -> Option<&'a str> {
    let bytes = tok.as_bytes();
    (bytes.len() > key.len() + 1
        && bytes[..key.len()].eq_ignore_ascii_case(key.as_bytes())
        && bytes[key.len()] == b'=')
        .then(|| &tok[key.len() + 1..])
}

/// The value of a `KEY="…"` / `KEY='…'` token, quotes removed if the deck quoted
/// it.
fn unquote(value: &str) -> &str {
    let value = value.trim();
    for quote in ['"', '\''] {
        if let Some(rest) = value.strip_prefix(quote)
            && let Some(inner) = rest.strip_suffix(quote)
        {
            return inner.trim();
        }
    }
    value
}

/// Pull the `FROM=`/`TO=` window off the tail of a `.meas` line.
///
/// The window is a property of every form, so it is taken off *before* the form
/// is dispatched: a `FROM=` is never a second signal, and a line that really has
/// two signals must still be reported as such.
fn take_window<'a>(rest: &[&'a str], line: &str) -> Result<(Vec<&'a str>, Window), String> {
    let mut body = Vec::with_capacity(rest.len());
    let mut window = Window::FULL;
    for &tok in rest {
        if let Some(value) = strip_key(tok, "FROM") {
            if window.from.is_some() {
                return Err(format!("duplicate FROM= in '{line}'"));
            }
            window.from =
                Some(parse_value(value).map_err(|error| format!("FROM= in '{line}': {error}"))?);
        } else if let Some(value) = strip_key(tok, "TO") {
            if window.to.is_some() {
                return Err(format!("duplicate TO= in '{line}'"));
            }
            window.to =
                Some(parse_value(value).map_err(|error| format!("TO= in '{line}': {error}"))?);
        } else {
            body.push(tok);
        }
    }
    if let (Some(from), Some(to)) = (window.from, window.to)
        && to < from
    {
        return Err(format!(
            "the measurement window TO={to} ends before it starts at FROM={from}: '{line}'"
        ));
    }
    Ok((body, window))
}

/// Byte offset of `token` inside `line` — the deck was split on whitespace, so
/// the token's own address is the exact position.
fn offset_in(line: &str, token: &str) -> usize {
    token.as_ptr() as usize - line.as_ptr() as usize
}

/// The expression of `PARAM='expr'` / `PARAM expr`: everything to the end of the
/// line.
///
/// Reading the rest of the line instead of the token stream is what makes
/// `PARAM='vmax * 2'` survive — a quoted expression with spaces is still one
/// expression, and truncating it at the first space would compute something else.
fn param_expression(line: &str, after_param: usize) -> Result<String, String> {
    let tail = line[after_param..].trim();
    if tail.is_empty() {
        return Err(format!(
            "PARAM needs an expression, as in \"PARAM='2*vmax'\": '{line}'"
        ));
    }
    let expr = unquote(tail).to_string();
    if expr.is_empty() {
        return Err(format!("PARAM= needs an expression: '{line}'"));
    }
    Ok(expr)
}

/// The condition and the `ERROR="…"` message of an `ASSERT` line.
///
/// `ERROR=` takes the rest of the line — quotes and spaces included — so
/// `ERROR="out of range"` arrives as one message instead of a message of `out`
/// followed by a condition of `range"`.
fn assert_expression(line: &str, after_assert: usize) -> Result<(String, Option<String>), String> {
    let tail = &line[after_assert..];
    let upper = tail.to_ascii_uppercase();
    let split = upper.match_indices("ERROR=").find_map(|(index, _)| {
        (index == 0 || tail[..index].ends_with(char::is_whitespace)).then_some(index)
    });
    let Some(index) = split else {
        let condition = tail.trim().to_string();
        if condition.is_empty() {
            return Err(format!(
                "ASSERT needs a condition, optionally followed by ERROR=\"message\": '{line}'"
            ));
        }
        return Ok((condition, None));
    };
    let condition = tail[..index].trim().to_string();
    if condition.is_empty() {
        return Err(format!("ASSERT needs a condition before ERROR=: '{line}'"));
    }
    let message = unquote(&tail[index + "ERROR=".len()..]).to_string();
    if message.is_empty() {
        return Err(format!("ERROR= needs the message text: '{line}'"));
    }
    Ok((condition, Some(message)))
}

fn push_spec(
    out: &mut Vec<MeasSpec>,
    analysis: Analysis,
    name: String,
    signal: Signal,
    op: Op,
    window: Window,
) {
    out.push(MeasSpec {
        unit: unit_of(&signal, &op),
        analysis,
        name,
        signal,
        op,
        window,
    });
}

/// Parse every `.meas` line in a netlist.
pub fn parse_meas(text: &str, names: &[&str]) -> Result<Vec<MeasSpec>, String> {
    let mut out = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        let toks: Vec<&str> = line.split_whitespace().collect();
        if toks
            .first()
            .is_none_or(|tok| !tok.eq_ignore_ascii_case(".meas"))
        {
            continue;
        }
        if toks.len() < 4 {
            return Err(format!("malformed measurement: '{line}'"));
        }
        let analysis = match toks[1].to_ascii_lowercase().as_str() {
            "tran" => Analysis::Tran,
            "ac" => Analysis::Ac,
            "dc" => return Err(format!("DC measurements are not supported: '{line}'")),
            other => return Err(format!("unknown analysis '{other}' in '{line}'")),
        };
        let name = toks[2].to_string();
        let (rest, window) = take_window(&toks[3..], line)?;
        let up = rest[0].to_ascii_uppercase();
        if up == "SLOPE" {
            if !window.is_full() {
                return Err(format!(
                    "SLOPE carries its own frequency band: write 'FROM f1 TO f2', \
                     not 'FROM=' / 'TO=': '{line}'"
                ));
            }
            if analysis != Analysis::Ac || rest.len() != 6 {
                return Err(format!("SLOPE needs 'vdb(out) FROM f1 TO f2': '{line}'"));
            }
            if !rest[2].eq_ignore_ascii_case("FROM") || !rest[4].eq_ignore_ascii_case("TO") {
                return Err(format!("SLOPE needs FROM and TO: '{line}'"));
            }
            let signal = parse_signal(rest[1], names)?;
            if signal.kind != SigKind::Vdb {
                return Err(format!("SLOPE requires vdb(out): '{line}'"));
            }
            let from = parse_value(rest[3])?;
            let to = parse_value(rest[5])?;
            if !(from > 0.0 && to > from) {
                return Err(format!("SLOPE requires 0 < FROM < TO: '{line}'"));
            }
            let op = Op::Slope { from, to };
            push_spec(&mut out, analysis, name, signal, op, window);
            continue;
        }
        if up == "WHEN" {
            if analysis != Analysis::Tran || rest.len() < 2 {
                return Err(format!(
                    "WHEN needs 'V(out)=level [RISE|FALL] [TD=<t>] [AT=<t>]': '{line}'"
                ));
            }
            let (sig_tok, level_tok) = rest[1]
                .split_once('=')
                .ok_or_else(|| format!("WHEN needs 'V(out)=level': '{line}'"))?;
            let signal = parse_signal(sig_tok, names)?;
            if signal.kind != SigKind::V {
                return Err(format!("WHEN requires V(out)=level: '{line}'"));
            }
            let mut edge = Edge::Any;
            let mut td = None;
            let mut at = None;
            for extra in &rest[2..] {
                if let Some(v) = strip_key(extra, "TD") {
                    if td.is_some() {
                        return Err(format!("duplicate TD in '{line}'"));
                    }
                    let delay = parse_value(v)?;
                    if delay < 0.0 {
                        return Err(format!("TD must be non-negative: '{line}'"));
                    }
                    td = Some(delay);
                } else if let Some(v) = strip_key(extra, "AT") {
                    if at.is_some() {
                        return Err(format!("duplicate AT= in '{line}'"));
                    }
                    at = Some(parse_value(v)?);
                } else {
                    if edge != Edge::Any {
                        return Err(format!(
                            "duplicate crossing qualifier in '{line}' (\
                             WHEN takes one of RISE or FALL)"
                        ));
                    }
                    if let Some(parsed) = parse_edge(extra)? {
                        edge = parsed;
                    }
                }
            }
            let op = Op::When {
                level: parse_value(level_tok)?,
                edge,
                td,
                at,
            };
            push_spec(&mut out, analysis, name, signal, op, window);
            continue;
        }
        if up == "TRIG" {
            if analysis != Analysis::Tran {
                return Err(format!("TRIG/TARG requires transient analysis: '{line}'"));
            }
            let trig = rest
                .get(1)
                .and_then(|t| t.split_once('='))
                .ok_or_else(|| format!("TRIG needs 'V(out)=level': '{line}'"))?;
            let signal = parse_signal(trig.0, names)?;
            if signal.kind != SigKind::V {
                return Err(format!("TRIG/TARG requires V(out)=level: '{line}'"));
            }
            let mut cursor = 2;
            let trig_edge = match rest.get(cursor) {
                Some(token) if !token.eq_ignore_ascii_case("TARG") => {
                    cursor += 1;
                    parse_edge(token)?.unwrap_or(Edge::Any)
                }
                _ => Edge::Any,
            };
            if !rest
                .get(cursor)
                .is_some_and(|token| token.eq_ignore_ascii_case("TARG"))
            {
                return Err(format!("TRIG needs a matching TARG: '{line}'"));
            }
            cursor += 1;
            let targ = rest
                .get(cursor)
                .and_then(|t| t.split_once('='))
                .ok_or_else(|| format!("TARG needs 'V(out)=level': '{line}'"))?;
            let targ_signal = parse_signal(targ.0, names)?;
            if targ_signal != signal {
                return Err(format!("TRIG and TARG must use the same signal: '{line}'"));
            }
            cursor += 1;
            let mut targ_edge = Edge::Any;
            if let Some(token) = rest.get(cursor) {
                targ_edge = parse_edge(token)?.unwrap_or(Edge::Any);
                cursor += 1;
            }
            if cursor != rest.len() {
                return Err(format!(
                    "unexpected token in TRIG/TARG measurement: '{line}'"
                ));
            }
            let op = Op::TrigTarg {
                trig: (parse_value(trig.1)?, trig_edge),
                targ: (parse_value(targ.1)?, targ_edge),
            };
            push_spec(&mut out, analysis, name, signal, op, window);
            continue;
        }
        if up == "FIND" || up == "FIND-AT" {
            if analysis != Analysis::Tran {
                return Err(format!("{up} needs a transient analysis: '{line}'"));
            }
            if rest.len() < 2 {
                return Err(format!("{up} needs 'V(out)=level [RISE|FALL]': '{line}'"));
            }
            let (sig_tok, level_tok) = rest[1].split_once('=').ok_or_else(|| {
                format!(
                    "{up} needs 'V(out)=level': '{line}' (the level goes after '=', \
                     as in '{up} V(out)=2.5'; 'AT=<time>' would ask for the sample \
                     nearest a time, which is not a defined reading here)"
                )
            })?;
            let signal = parse_signal(sig_tok, names)?;
            if signal.kind != SigKind::V {
                return Err(format!("{up} requires V(out)=level: '{line}'"));
            }
            let mut edge = Edge::Any;
            for extra in &rest[2..] {
                if edge != Edge::Any {
                    return Err(format!(
                        "duplicate crossing qualifier in '{line}' \
                         ({up} takes one of RISE or FALL)"
                    ));
                }
                if let Some(parsed) = parse_edge(extra)? {
                    edge = parsed;
                }
            }
            let op = Op::FindAt {
                level: parse_value(level_tok)?,
                edge,
            };
            push_spec(&mut out, analysis, name, signal, op, window);
            continue;
        }
        if up == "INTEGRAL" || up == "INTEGRATE" {
            if analysis != Analysis::Tran {
                return Err(format!("{up} needs a transient analysis: '{line}'"));
            }
            if rest.len() != 2 {
                return Err(format!("{up} takes exactly one signal: '{line}'"));
            }
            let signal = parse_signal(rest[1], names)?;
            if signal.kind != SigKind::V {
                return Err(format!(
                    "{up} requires V(out): the area under dB or degrees is \
                     not a quantity: '{line}'"
                ));
            }
            let op = Op::Integral;
            push_spec(&mut out, analysis, name, signal, op, window);
            continue;
        }
        if up == "PARAM" || strip_key(rest[0], "PARAM").is_some() {
            if window.is_full() {
                // `PARAM=expr` keeps the expression inside the first token;
                // `PARAM expr` starts after it. Both continue to the end of line.
                let start = match strip_key(rest[0], "PARAM") {
                    Some(value) => offset_in(line, rest[0]) + (rest[0].len() - value.len()),
                    None => offset_in(line, rest[0]) + rest[0].len(),
                };
                let expr = param_expression(line, start)?;
                // `PARAM` reads measurements, not samples: a window has no
                // signal to restrict, so saying so beats silently ignoring it.
                let signal = Signal {
                    kind: SigKind::V,
                    a: 0,
                    b: 0,
                };
                let op = Op::Param { expr };
                push_spec(&mut out, analysis, name, signal, op, window);
                continue;
            }
            return Err(format!(
                "PARAM has no signal of its own, so a FROM=/TO= window has nothing \
                 to restrict: '{line}'"
            ));
        }
        if up == "ASSERT" {
            if window.is_full() {
                let after = offset_in(line, rest[0]) + rest[0].len();
                let (expr, message) = assert_expression(line, after)?;
                let signal = Signal {
                    kind: SigKind::V,
                    a: 0,
                    b: 0,
                };
                let op = Op::Assert { expr, message };
                push_spec(&mut out, analysis, name, signal, op, window);
                continue;
            }
            return Err(format!(
                "ASSERT has no signal of its own, so a FROM=/TO= window has nothing \
                 to restrict: '{line}'"
            ));
        }
        let stat = match up.as_str() {
            "MAX" => Stat::Max,
            "MIN" => Stat::Min,
            "AVG" => Stat::Avg,
            "RMS" => Stat::Rms,
            "PP" => Stat::Pp,
            other => {
                return Err(format!(
                    "unsupported measurement '{other}' in '{line}' \
                     (supported: MAX MIN AVG RMS PP, INTEGRATE, FIND-AT, WHEN, \
                     TRIG/TARG, PARAM, ASSERT, and AC SLOPE; every form except \
                     PARAM/ASSERT takes an optional FROM=/TO= window)"
                ));
            }
        };
        if rest.len() != 2 {
            // A bare `FROM`/`TO` (the way `SLOPE` writes its band) is a window
            // written wrong, not a second signal.
            let misspelt_window = rest
                .iter()
                .any(|tok| tok.eq_ignore_ascii_case("FROM") || tok.eq_ignore_ascii_case("TO"));
            return Err(if misspelt_window {
                format!(
                    "measurement windows are written 'FROM=<t> TO=<t>', \
                     with an equals sign: '{line}'"
                )
            } else {
                format!("{} takes exactly one signal: '{line}'", up)
            });
        }
        let signal = parse_signal(rest[1], names)?;
        let op = Op::Stat(stat);
        push_spec(&mut out, analysis, name, signal, op, window);
    }
    Ok(out)
}

/// Samples of `x` that fall inside the measurement window, as `[start, end)`.
///
/// A window that misses the record is a failure with a reason, never a
/// statistic over the samples that happen to remain.
fn window_range(x: &[f64], window: Window, axis: &str) -> Result<(usize, usize), String> {
    if window.is_full() {
        return Ok((0, x.len()));
    }
    let (first, last) = match (x.first(), x.last()) {
        (Some(first), Some(last)) => (*first, *last),
        _ => return Err("measurement window needs a record with samples".to_string()),
    };
    if let Some(from) = window.from
        && from > last
    {
        return Err(format!(
            "FROM={from} is past the end of the record ({axis} runs to {last})"
        ));
    }
    if let Some(to) = window.to
        && to < first
    {
        return Err(format!(
            "TO={to} is before the start of the record ({axis} starts at {first})"
        ));
    }
    let start = window
        .from
        .map(|from| x.partition_point(|value| *value < from))
        .unwrap_or(0);
    let end = window
        .to
        .map(|to| x.partition_point(|value| *value <= to))
        .unwrap_or(x.len());
    if end <= start {
        return Err(format!(
            "the measurement window {}..{} holds no sample of a record spanning \
             {axis} = {first}..{last}",
            window.from.unwrap_or(first),
            window.to.unwrap_or(last)
        ));
    }
    Ok((start, end))
}

fn trace_data<'a>(t: &'a [f64], y: &'a [f64]) -> Result<&'a [f64], String> {
    if t.len() != y.len() {
        return Err(format!(
            "time/data length mismatch: {} != {}",
            t.len(),
            y.len()
        ));
    }
    if let Some(i) = t.iter().position(|v| !v.is_finite()) {
        return Err(format!("non-finite time sample at index {i}"));
    }
    if let Some(i) = y.iter().position(|v| !v.is_finite()) {
        return Err(format!("non-finite signal sample at index {i}"));
    }
    if t.windows(2).any(|w| w[1] <= w[0]) {
        return Err("time samples must be strictly increasing".to_string());
    }
    Ok(y)
}

fn crossings(x: &[f64], y: &[f64], level: f64, edge: Edge, td: Option<f64>) -> Vec<f64> {
    let mut out = Vec::new();
    if x.len() != y.len() || x.len() < 2 || !level.is_finite() {
        return out;
    }
    for i in 1..x.len() {
        let (x0, x1) = (x[i - 1], x[i]);
        let (y0, y1) = (y[i - 1] - level, y[i] - level);
        let rising = (y0 < 0.0 && y1 >= 0.0) || (i == 1 && y0 == 0.0 && y1 > 0.0);
        let falling = (y0 > 0.0 && y1 <= 0.0) || (i == 1 && y0 == 0.0 && y1 < 0.0);
        let hit = match edge {
            Edge::Rise => rising,
            Edge::Fall => falling,
            Edge::Any => rising || falling,
        };
        if !hit {
            continue;
        }
        let tc = if y1 == 0.0 {
            x1
        } else if y0 == 0.0 {
            x0
        } else {
            let frac = -y0 / (y1 - y0);
            x0 + frac * (x1 - x0)
        };
        if td.is_none_or(|delay| tc >= delay) {
            out.push(tc);
        }
    }
    out
}

/// Relative dB of a complex node voltage, floored at [`DB_FLOOR_DB`] so that a
/// node with no response reads as the scale limit instead of an invented one.
fn db(c: Cx) -> f64 {
    (20.0 * c.mag().log10()).max(DB_FLOOR_DB)
}

/// One AC sample of a `.meas` signal. `Ok(None)` is *absence*, not an error: the
/// phasor is exactly zero, so the signal has no value there (today only the
/// phase, whose contract `Cx::try_phase` refuses to define for zero).
fn sample_ac(sig: Signal, freq: usize, node_voltages: &[Vec<Cx>]) -> Result<Option<f64>, String> {
    let row = node_voltages
        .get(freq)
        .ok_or_else(|| format!("missing AC sample at index {freq}"))?;
    let a = row
        .get(sig.a)
        .ok_or_else(|| format!("missing AC node index {}", sig.a))?;
    let b = row
        .get(sig.b)
        .ok_or_else(|| format!("missing AC node index {}", sig.b))?;
    if !a.re.is_finite() || !a.im.is_finite() || !b.re.is_finite() || !b.im.is_finite() {
        return Err(format!("non-finite AC sample at index {freq}"));
    }
    let v = *a - *b;
    let value = match sig.kind {
        SigKind::V | SigKind::Vm => v.re.hypot(v.im),
        SigKind::Vdb => db(v),
        // A zero phasor carries no phase. Reporting it as 0° would invent a
        // reading, and reporting it as a bad sample would blame the solver for
        // a finite record — so the sample is reported as missing.
        SigKind::Vp if v == Cx::ZERO => return Ok(None),
        SigKind::Vp => v.phase().to_degrees(),
    };
    if value.is_finite() {
        Ok(Some(value))
    } else {
        Err(format!("non-finite AC sample at index {freq}"))
    }
}

/// Interpolate `y` over a strictly increasing `x` at `target` (log-linear).
fn interpolate_log(x: &[f64], y: &[f64], target: f64) -> Option<f64> {
    if x.is_empty() || y.len() != x.len() {
        return None;
    }
    if target < *x.first()? || target > *x.last()? {
        return None;
    }
    let right = x.partition_point(|value| *value < target);
    // `target == x[0]` leaves `right == 0`: the first sample *is* the answer.
    if right == 0 {
        return y.first().copied();
    }
    if x[right - 1] == target {
        return y.get(right - 1).copied();
    }
    if right >= x.len() || x[right] == target {
        return y.get(right).copied();
    }
    let (x0, x1) = (x[right - 1], x[right]);
    let (y0, y1) = (y[right - 1], y[right]);
    let fraction = (target.ln() - x0.ln()) / (x1.ln() - x0.ln());
    let value = y0 + fraction * (y1 - y0);
    value.is_finite().then_some(value)
}

/// The measurements taken so far, so `PARAM`/`ASSERT` can compute from them.
///
/// Only values that exist are recorded: a failed measurement has no number, and
/// a `PARAM` that reads it must say "unknown name" rather than read a `0.0` the
/// tool never measured.
#[derive(Debug, Default)]
struct Taken {
    values: std::collections::HashMap<String, f64>,
}

impl Taken {
    fn record(&mut self, result: &MeasResult) {
        if result.ok && result.value.is_finite() {
            self.values
                .insert(result.name.to_ascii_lowercase(), result.value);
        }
    }
}

/// `expr::Ctx` over [`Taken`].
///
/// `node()` answers `NaN` on purpose: `V()` is refused when the expression is
/// compiled, so there is no sample for it to read and a value must not be
/// invented for it.
struct TakenCtx<'a>(&'a Taken);

impl crate::expr::Ctx for TakenCtx<'_> {
    fn node(&self, _index: usize) -> f64 {
        f64::NAN
    }
    fn branch(&self, name: &str) -> f64 {
        self.0
            .values
            .get(&name.to_ascii_lowercase())
            .copied()
            .unwrap_or(f64::NAN)
    }
}

/// Compile and evaluate a `PARAM`/`ASSERT` expression over [`Taken`].
fn eval_meas_expr(kind: &str, src: &str, taken: &Taken) -> Result<f64, String> {
    let mut net = |_: &str| 0usize;
    let expr = crate::expr::parse(src, &taken.values, &mut net)
        .map_err(|error| format!("{kind} expression '{src}': {error}"))?;
    let mut nodes = std::collections::BTreeSet::new();
    expr.collect_nodes(&mut nodes);
    if !nodes.is_empty() {
        return Err(format!(
            "{kind} expression '{src}' reads V(), but it computes from measured \
             values, not from samples: measure the signal first \
             (.meas tran vout MAX V(out)) and then use 'vout'"
        ));
    }
    let mut branches = std::collections::BTreeSet::new();
    expr.collect_branches(&mut branches);
    if !branches.is_empty() {
        return Err(format!(
            "{kind} expression '{src}' reads a source current, which no \
             measurement of this set carries"
        ));
    }
    expr.try_eval(&TakenCtx(taken))
        .map_err(|error| format!("{kind} expression '{src}': {error}"))
}

/// `PARAM` and `ASSERT`, which read no signal and therefore no record.
fn eval_expr_op(spec: &MeasSpec, taken: &Taken) -> MeasResult {
    match &spec.op {
        Op::Param { expr } => match eval_meas_expr("PARAM", expr, taken) {
            Ok(value) => MeasResult::ok(spec, value),
            Err(error) => MeasResult::err(spec, error),
        },
        Op::Assert { expr, message } => match eval_meas_expr("ASSERT", expr, taken) {
            // A condition reads as a boolean: `1` for true, and `0` for false —
            // which fails the measurement and carries the deck's own message.
            Ok(value) if value != 0.0 => MeasResult::ok(spec, 1.0),
            Ok(_) => MeasResult::err(
                spec,
                message
                    .clone()
                    .unwrap_or_else(|| format!("ASSERT condition '{expr}' is false")),
            ),
            Err(error) => MeasResult::err(spec, error),
        },
        _ => MeasResult::err(spec, "expression form used where a signal is required"),
    }
}

fn is_expr_op(spec: &MeasSpec) -> bool {
    matches!(spec.op, Op::Param { .. } | Op::Assert { .. })
}

/// Evaluate `.meas` statements against an AC sweep.
pub fn eval_ac(specs: &[MeasSpec], freqs: &[f64], node_voltages: &[Vec<Cx>]) -> Vec<MeasResult> {
    let mut taken = Taken::default();
    let mut out = Vec::new();
    for spec in specs.iter().filter(|s| s.analysis == Analysis::Ac) {
        let result = if is_expr_op(spec) {
            eval_expr_op(spec, &taken)
        } else {
            eval_ac_one(spec, freqs, node_voltages)
        };
        taken.record(&result);
        out.push(result);
    }
    out
}

fn eval_ac_one(spec: &MeasSpec, freqs: &[f64], node_voltages: &[Vec<Cx>]) -> MeasResult {
    if freqs.len() != node_voltages.len() {
        return MeasResult::err(spec, "frequency/data length mismatch");
    }
    if freqs.is_empty() {
        return MeasResult::err(spec, "AC sweep is empty");
    }
    if freqs
        .iter()
        .any(|value| !value.is_finite() || *value <= 0.0)
        || freqs.windows(2).any(|w| w[1] <= w[0])
    {
        return MeasResult::err(
            spec,
            "AC frequencies must be finite, positive, and increasing",
        );
    }
    let mut y = Vec::with_capacity(freqs.len());
    let mut absent = 0usize;
    let mut first_absent = 0usize;
    for k in 0..freqs.len() {
        match sample_ac(spec.signal, k, node_voltages) {
            Ok(Some(value)) => y.push(value),
            Ok(None) => {
                if absent == 0 {
                    first_absent = k;
                }
                absent += 1;
            }
            Err(error) => return MeasResult::err(spec, error),
        }
    }
    // A hole in the record makes every statistic over it a statistic over a
    // different sweep, so the measurement is absent rather than computed from
    // the samples that happen to exist. Only this measurement is affected: the
    // rest of the set still evaluates.
    if absent > 0 {
        return MeasResult::absent(
            spec,
            format!(
                "no response: the phase is undefined at {} Hz (|V| = 0); \
                 {absent} of {} samples carry no value",
                freqs[first_absent],
                freqs.len()
            ),
        );
    }
    let (start, end) = match window_range(freqs, spec.window, "the frequency axis") {
        Ok(range) => range,
        Err(error) => return MeasResult::err(spec, error),
    };
    let (f, y) = (&freqs[start..end], &y[start..end]);
    match &spec.op {
        Op::Stat(stat) => match stat_of(*stat, y) {
            Ok(value) => MeasResult::ok(spec, value),
            Err(error) => MeasResult::err(spec, error),
        },
        Op::Slope { from, to } if spec.signal.kind == SigKind::Vdb => {
            match (interpolate_log(f, y, *from), interpolate_log(f, y, *to)) {
                (Some(y1), Some(y2)) => {
                    let value = (y2 - y1) / (to / from).log2();
                    if value.is_finite() {
                        MeasResult::ok(spec, value)
                    } else {
                        MeasResult::err(spec, "SLOPE produced a non-finite value")
                    }
                }
                _ => MeasResult::err(spec, "SLOPE endpoints are outside the AC sweep"),
            }
        }
        Op::Slope { .. } => MeasResult::err(spec, "SLOPE requires a vdb signal"),
        _ => MeasResult::err(spec, "operation is not valid for AC analysis"),
    }
}

/// Evaluate `.meas` statements against a transient run.
pub fn eval_tran(specs: &[MeasSpec], t: &[f64], node_voltages: &[Vec<f64>]) -> Vec<MeasResult> {
    let mut taken = Taken::default();
    let mut out = Vec::new();
    for spec in specs
        .iter()
        .filter(|s| s.analysis == Analysis::Tran || s.analysis == Analysis::Dc)
    {
        let result = if is_expr_op(spec) {
            eval_expr_op(spec, &taken)
        } else {
            eval_tran_one(spec, t, node_voltages)
        };
        taken.record(&result);
        out.push(result);
    }
    out
}

fn eval_tran_one(spec: &MeasSpec, t: &[f64], node_voltages: &[Vec<f64>]) -> MeasResult {
    if t.len() != node_voltages.len() {
        return MeasResult::err(spec, "time/data length mismatch");
    }
    if t.is_empty() {
        return MeasResult::err(spec, "measurement has no samples");
    }
    let expected = node_voltages.first().map(Vec::len).unwrap_or(0);
    if let Some(k) = node_voltages.iter().position(|row| row.len() != expected) {
        return MeasResult::err(spec, format!("inconsistent row width at index {k}"));
    }
    if spec.signal.a >= expected || spec.signal.b >= expected {
        return MeasResult::err(spec, "signal node index is out of range");
    }
    let y: Result<Vec<f64>, String> = node_voltages
        .iter()
        .map(|row| {
            let value = row[spec.signal.a] - row[spec.signal.b];
            if value.is_finite() {
                Ok(value)
            } else {
                Err("non-finite differential signal".to_string())
            }
        })
        .collect();
    let y = match y {
        Ok(y) => y,
        Err(error) => return MeasResult::err(spec, error),
    };
    if let Err(error) = trace_data(t, &y) {
        return MeasResult::err(spec, error);
    }
    // Everything past this point reads only the samples inside the window, so
    // the window is one restriction for every form.
    let (start, end) = match window_range(t, spec.window, "the time axis") {
        Ok(range) => range,
        Err(error) => return MeasResult::err(spec, error),
    };
    let (tw, yw) = (&t[start..end], &y[start..end]);
    let result = match &spec.op {
        Op::Stat(stat) => stat_of(*stat, yw),
        Op::When {
            level,
            edge,
            td,
            at,
        } => {
            let mut hits = crossings(tw, yw, *level, *edge, *td);
            if let Some(at) = at {
                hits = nearest(hits, *at);
            }
            hits.first().copied().ok_or_else(|| {
                let mut why = format!("crossing of level {level} not found");
                if *edge != Edge::Any {
                    why.push_str(&format!(" ({edge} crossing)", edge = edge.named()));
                }
                if let Some(td) = td {
                    why.push_str(&format!(" at or after TD={td}"));
                }
                if let Some(at) = at {
                    why.push_str(&format!(" nearest AT={at}"));
                }
                why
            })
        }
        Op::FindAt { level, edge } => crossings(tw, yw, *level, *edge, None)
            .first()
            .copied()
            .ok_or_else(|| {
                format!(
                    "crossing of level {level} not found ({edge} crossing, \
                     inside the measurement window)",
                    edge = edge.named()
                )
            }),
        Op::TrigTarg { trig, targ } => {
            let after = crossings(tw, yw, trig.0, trig.1, None);
            match (after.first(), targ_target(tw, yw, &after, *targ)) {
                (Some(t0), Some(t1)) => Ok(t1 - t0),
                _ => Err("TRIG/TARG crossing not found".to_string()),
            }
        }
        Op::Integral => integrate(tw, yw),
        _ => Err("operation is not valid for transient analysis".to_string()),
    };
    match result {
        Ok(value) if value.is_finite() => MeasResult::ok(spec, value),
        Ok(_) => MeasResult::err(spec, "measurement produced a non-finite value"),
        Err(error) => MeasResult::err(spec, error),
    }
}

/// The crossing closest to `at` — the SPICE meaning of `WHEN … AT=<t>`.
fn nearest(mut hits: Vec<f64>, at: f64) -> Vec<f64> {
    hits.sort_by(|a, b| (a - at).abs().total_cmp(&(b - at).abs()));
    hits.truncate(1);
    hits
}

/// Trapezoidal area under the trace over the window, in V·s for a voltage.
///
/// This is the integral, not the mean value: `INTEGRATE` over 1 ms of a 5 V
/// signal answers 5 mV·s. Divide by the window length for an average.
fn integrate(t: &[f64], y: &[f64]) -> Result<f64, String> {
    if t.len() < 2 {
        return Err("INTEGRATE needs at least two samples in the window".to_string());
    }
    let area = t
        .windows(2)
        .zip(y.windows(2))
        .map(|(tw, yw)| 0.5 * (yw[0] + yw[1]) * (tw[1] - tw[0]))
        .sum::<f64>();
    if area.is_finite() {
        Ok(area)
    } else {
        Err("INTEGRATE produced a non-finite area".to_string())
    }
}

/// First target crossing that happens after the trigger crossing.
fn targ_target(t: &[f64], y: &[f64], after: &[f64], targ: (f64, Edge)) -> Option<f64> {
    let t0 = *after.first()?;
    crossings(t, y, targ.0, targ.1, Some(t0))
        .into_iter()
        .find(|value| *value > t0)
}

fn stat_of(stat: Stat, y: &[f64]) -> Result<f64, String> {
    if y.is_empty() {
        return Err("measurement has no samples".to_string());
    }
    if let Some(i) = y.iter().position(|value| !value.is_finite()) {
        return Err(format!("non-finite signal sample at index {i}"));
    }
    let mut min = y[0];
    let mut max = y[0];
    for &value in &y[1..] {
        min = min.min(value);
        max = max.max(value);
    }
    let value = match stat {
        Stat::Max => max,
        Stat::Min => min,
        Stat::Avg => {
            let mut mean = 0.0;
            for (index, value) in y.iter().copied().enumerate() {
                mean += (value - mean) / (index + 1) as f64;
            }
            mean
        }
        Stat::Rms => {
            let scale = y
                .iter()
                .fold(0.0_f64, |scale, value| scale.max(value.abs()));
            if scale == 0.0 {
                0.0
            } else {
                scale
                    * (y.iter().map(|value| (value / scale).powi(2)).sum::<f64>() / y.len() as f64)
                        .sqrt()
            }
        }
        Stat::Pp => max - min,
    };
    if value.is_finite() {
        Ok(value)
    } else {
        Err("statistic produced a non-finite value".to_string())
    }
}

// ---------------------------------------------------------------------------
// Spectral analysis
// ---------------------------------------------------------------------------

/// One-sided power spectral density of a uniformly sampled signal (V²/Hz).
#[derive(Debug, Clone)]
pub struct Spectrum {
    pub freqs: Vec<f64>,
    pub psd: Vec<f64>,
    /// Frequency resolution (Hz).
    pub df: f64,
    pub error: Option<String>,
}

/// Hann-windowed periodogram. The record is zero-padded to a power of two.
pub fn psd(t: &[f64], y: &[f64]) -> Spectrum {
    let invalid = |error: String| Spectrum {
        freqs: vec![],
        psd: vec![],
        df: 0.0,
        error: Some(error),
    };
    if t.len() != y.len() {
        return invalid(format!(
            "time/data length mismatch: {} != {}",
            t.len(),
            y.len()
        ));
    }
    let n = y.len();
    if n < 4 {
        return invalid(format!("PSD needs at least 4 samples, got {n}"));
    }
    if t.iter().any(|value| !value.is_finite()) || y.iter().any(|value| !value.is_finite()) {
        return invalid("PSD input contains a non-finite sample".to_string());
    }
    let dt = (t[n - 1] - t[0]) / (n as f64 - 1.0);
    if !dt.is_finite() || dt <= 0.0 || t.windows(2).any(|w| (w[1] - w[0] - dt).abs() > dt * 1e-9) {
        return invalid("PSD requires uniformly spaced, increasing time samples".to_string());
    }
    let fs = 1.0 / dt;
    let mut len = 1usize;
    while len < n {
        len <<= 1;
    }
    let mut re = vec![0.0; len];
    let mut im = vec![0.0; len];
    let mut win_energy = 0.0;
    let mut mean = 0.0;
    for (index, value) in y.iter().copied().enumerate() {
        mean += (value - mean) / (index + 1) as f64;
    }
    for i in 0..n {
        let w = 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / (n as f64 - 1.0)).cos();
        win_energy += w * w;
        re[i] = (y[i] - mean) * w;
    }
    fft_in_place(&mut re, &mut im);
    let half = len / 2;
    let norm = 2.0 / (fs * win_energy);
    let mut freqs = Vec::with_capacity(half);
    let mut psd_v = Vec::with_capacity(half);
    for k in 1..half {
        let p = (re[k] * re[k] + im[k] * im[k]) * norm;
        freqs.push(k as f64 * fs / len as f64);
        psd_v.push(p);
    }
    Spectrum {
        freqs,
        psd: psd_v,
        df: fs / len as f64,
        error: None,
    }
}

/// In-place iterative radix-2 FFT (no dependencies).
fn fft_in_place(re: &mut [f64], im: &mut [f64]) {
    let n = re.len();
    if n <= 1 {
        return;
    }
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let ang = -2.0 * std::f64::consts::PI / len as f64;
        let (wr, wi) = (ang.cos(), ang.sin());
        let mut i = 0;
        while i < n {
            let (mut cr, mut ci) = (1.0, 0.0);
            for k in 0..len / 2 {
                let (ur, ui) = (re[i + k], im[i + k]);
                let (vr, vi) = (
                    re[i + k + len / 2] * cr - im[i + k + len / 2] * ci,
                    re[i + k + len / 2] * ci + im[i + k + len / 2] * cr,
                );
                re[i + k] = ur + vr;
                im[i + k] = ui + vi;
                re[i + k + len / 2] = ur - vr;
                im[i + k + len / 2] = ui - vi;
                let ncr = cr * wr - ci * wi;
                ci = cr * wi + ci * wr;
                cr = ncr;
            }
            i += len;
        }
        len <<= 1;
    }
}

/// Mean PSD inside a band, plus how far it sits below the record's peak (in dB).
pub fn band_level(spec: &Spectrum, f_lo: f64, f_hi: f64) -> (f64, f64) {
    if spec.freqs.len() != spec.psd.len()
        || !f_lo.is_finite()
        || !f_hi.is_finite()
        || f_lo <= 0.0
        || f_hi <= f_lo
    {
        return (0.0, f64::NEG_INFINITY);
    }
    let peak = spec.psd.iter().copied().fold(0.0_f64, f64::max);
    let mut sum = 0.0;
    let mut count = 0usize;
    for (frequency, power) in spec.freqs.iter().zip(spec.psd.iter()) {
        if !frequency.is_finite() || !power.is_finite() || *power < 0.0 {
            return (0.0, f64::NEG_INFINITY);
        }
        if *frequency >= f_lo && *frequency <= f_hi && *power > 0.0 {
            sum += power;
            count += 1;
        }
    }
    if count == 0 || peak <= 0.0 || !sum.is_finite() {
        return (0.0, f64::NEG_INFINITY);
    }
    let mean = sum / count as f64;
    let relative = 10.0 * (mean / peak).log10();
    if relative.is_finite() {
        (mean, relative)
    } else {
        (0.0, f64::NEG_INFINITY)
    }
}

/// Least-squares slope of the PSD between `f_lo` and `f_hi`, in dB/decade.
///
/// The band is cut into `bins` log-spaced bins; every bin is closed at `f_hi`,
/// so power above the fit band (a tone elsewhere in the record, say) can never
/// leak into the last bin and tilt the slope.
pub fn spectral_slope(spec: &Spectrum, f_lo: f64, f_hi: f64, bins: usize) -> (f64, f64, usize) {
    let bins = bins.max(3);
    if spec.error.is_some()
        || spec.freqs.len() != spec.psd.len()
        || !f_lo.is_finite()
        || !f_hi.is_finite()
        || f_lo <= 0.0
        || f_hi <= f_lo
    {
        return (0.0, 0.0, 0);
    }
    let (l0, l1) = (f_lo.log10(), f_hi.log10());
    let mut xs = Vec::new();
    let mut ys = Vec::new();
    let bin_width = (l1 - l0) / bins as f64;
    for b in 0..bins {
        let log_a = l0 + bin_width * b as f64;
        let log_z = if b + 1 == bins { l1 } else { log_a + bin_width };
        let a = 10f64.powf(log_a);
        let z = 10f64.powf(log_z);
        let mut sum = 0.0;
        let mut weight = 0.0;
        for (frequency, power) in spec.freqs.iter().zip(spec.psd.iter()) {
            if !frequency.is_finite() || !power.is_finite() || *power < 0.0 {
                return (0.0, 0.0, 0);
            }
            let inside = if b + 1 == bins {
                *frequency >= a && *frequency <= f_hi
            } else {
                *frequency >= a && *frequency < z
            };
            if inside && *power > 0.0 {
                let w = (frequency / a).ln().max(0.0);
                sum += power * w;
                weight += w;
            }
        }
        if weight > 0.0 {
            xs.push((log_a + log_z) * 0.5);
            ys.push((sum / weight).log10());
        }
    }
    if xs.len() < 4 {
        return (0.0, 0.0, xs.len());
    }
    let n = xs.len() as f64;
    let mx = xs.iter().sum::<f64>() / n;
    let my = ys.iter().sum::<f64>() / n;
    let mut sxy = 0.0;
    let mut sxx = 0.0;
    for i in 0..xs.len() {
        sxy += (xs[i] - mx) * (ys[i] - my);
        sxx += (xs[i] - mx) * (xs[i] - mx);
    }
    if !(sxx > 0.0) {
        return (0.0, 0.0, xs.len());
    }
    let slope = sxy / sxx;
    let ss_tot: f64 = ys.iter().map(|y| (y - my) * (y - my)).sum();
    let ss_res: f64 = xs
        .iter()
        .zip(ys.iter())
        .map(|(x, y)| {
            let predicted = my + slope * (x - mx);
            (y - predicted) * (y - predicted)
        })
        .sum();
    let r2 = if ss_tot > 0.0 {
        1.0 - ss_res / ss_tot
    } else {
        1.0
    };
    let slope = slope * 10.0;
    if slope.is_finite() && r2.is_finite() {
        (slope, r2.clamp(0.0, 1.0), xs.len())
    } else {
        (0.0, 0.0, 0)
    }
}

/// How far the strongest bin of a band stands above that band's mean, in dB,
/// above which the band is dominated by one line rather than by a spectrum.
///
/// 12 dB is the criterion of decision 04-D5/B: an exponential (white) set of
/// bins peaks ≈ 7 dB over its mean, a smooth 1/f set less, while a discrete line
/// sits tens of dB up because its power lands in one bin.
pub const TONE_IN_BAND_DB: f64 = 12.0;

/// Peak power inside `f_lo..=f_hi` and how far it stands above the mean power of
/// the same band, in dB. `None` when the band holds no usable bin.
///
/// A tone, a clock spur or a switching regulator's ripple puts its power into one
/// bin; any smooth spectrum stays within a few dB. This is therefore the
/// measurement a "white / pink / red" verdict has to be taken against: a slope
/// fitted across a line is the slope of the window's leakage, not of the noise.
/// The mean is over the band's non-zero bins, the same convention as
/// [`band_level`].
pub fn band_peak(spec: &Spectrum, f_lo: f64, f_hi: f64) -> Option<(f64, f64)> {
    if spec.freqs.len() != spec.psd.len()
        || !f_lo.is_finite()
        || !f_hi.is_finite()
        || f_lo <= 0.0
        || f_hi <= f_lo
    {
        return None;
    }
    let mut peak = 0.0_f64;
    let mut sum = 0.0;
    let mut count = 0usize;
    for (frequency, power) in spec.freqs.iter().zip(spec.psd.iter()) {
        if !frequency.is_finite() || !power.is_finite() || *power < 0.0 {
            return None;
        }
        if *frequency >= f_lo && *frequency <= f_hi {
            peak = peak.max(*power);
            if *power > 0.0 {
                sum += *power;
                count += 1;
            }
        }
    }
    if count == 0 || peak <= 0.0 || !(sum.is_finite() && sum > 0.0) {
        return None;
    }
    let above_mean = 10.0 * (peak / (sum / count as f64)).log10();
    above_mean.is_finite().then_some((peak, above_mean))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlopeWarning {
    None,
    NarrowBand,
    PoorFit,
    /// The band is dominated by one bin ([`TONE_IN_BAND_DB`]): the fitted slope
    /// belongs to the analysis window's leakage, so no noise-colour verdict may
    /// be made from it.
    ToneLike,
}

#[derive(Debug, Clone, Copy)]
pub struct SlopeResult {
    pub slope: f64,
    pub r2: f64,
    pub bins: usize,
    pub warning: SlopeWarning,
    /// Peak bin inside the fit band and how far it is above the band mean (dB) —
    /// the number behind [`SlopeWarning::ToneLike`], so a caller can print the
    /// measurement instead of a verdict.
    pub in_band_peak: Option<(f64, f64)>,
}

/// The one place a PSD slope is classified, so a caller never has to re-derive
/// the verdict (decision 04-D5/B).
pub fn spectral_slope_checked(spec: &Spectrum, f_lo: f64, f_hi: f64, bins: usize) -> SlopeResult {
    let (slope, r2, fit_bins) = spectral_slope(spec, f_lo, f_hi, bins);
    let in_band_peak = band_peak(spec, f_lo, f_hi);
    let warning = if spec.error.is_some() || fit_bins < 4 {
        SlopeWarning::NarrowBand
    } else if in_band_peak.is_some_and(|(_, above_mean)| above_mean > TONE_IN_BAND_DB) {
        SlopeWarning::ToneLike
    } else if r2 < 0.5 {
        SlopeWarning::PoorFit
    } else {
        SlopeWarning::None
    };
    SlopeResult {
        slope,
        r2,
        bins: fit_bins,
        warning,
        in_band_peak,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names<'a>(values: &'a [&'a str]) -> Vec<&'a str> {
        values.to_vec()
    }

    fn result_for(source: &str, t: &[f64], rows: &[Vec<f64>]) -> MeasResult {
        let names = ["0", "out", "in"];
        let specs = parse_meas(source, &names).unwrap();
        eval_tran(&specs, t, rows).swap_remove(0)
    }

    #[test]
    fn parse_and_stats() {
        let n = names(&["0", "out", "in"]);
        let specs = parse_meas(
            "* x\n.meas tran vmax MAX V(out)\n.meas tran vpp PP V(out)\n.meas tran vrms RMS V(out)\n",
            &n,
        )
        .unwrap();
        assert_eq!(specs.len(), 3);
        let t = vec![0.0, 1.0, 2.0, 3.0];
        let ov = vec![
            vec![0.0, 0.0, 0.0],
            vec![0.0, 1.0, 0.0],
            vec![0.0, 3.0, 0.0],
            vec![0.0, 0.0, 0.0],
        ];
        let r = eval_tran(&specs, &t, &ov);
        let get = |k: &str| r.iter().find(|x| x.name == k).unwrap().value;
        assert!((get("vmax") - 3.0).abs() < 1e-12);
        assert!((get("vpp") - 3.0).abs() < 1e-12);
        assert!((get("vrms") - (10f64 / 4.0).sqrt()).abs() < 1e-12);
        assert!(r.iter().all(|result| result.ok && result.error.is_none()));
    }

    #[test]
    fn invalid_stats_fail_with_diagnostics() {
        for stat in ["MAX", "MIN", "AVG", "RMS", "PP"] {
            let source = format!(".meas tran value {stat} V(out)");
            let empty = result_for(&source, &[], &[]);
            assert!(
                !empty.ok && empty.value == 0.0 && empty.error.is_some(),
                "{stat}: {empty:?}"
            );
            let nonfinite = result_for(
                &source,
                &[0.0, 1.0],
                &[vec![0.0, f64::NAN, 0.0], vec![0.0, 1.0, 0.0]],
            );
            assert!(
                !nonfinite.ok && nonfinite.value == 0.0 && nonfinite.error.is_some(),
                "{stat}: {nonfinite:?}"
            );
        }
    }

    #[test]
    fn mismatched_measurement_inputs_fail_without_panics() {
        let source = ".meas tran value MAX V(out)";
        let time_data = result_for(source, &[0.0], &[]);
        assert!(!time_data.ok && time_data.error.unwrap().contains("length mismatch"));
        let row_width = result_for(source, &[0.0, 1.0], &[vec![0.0, 1.0, 0.0], vec![0.0]]);
        assert!(!row_width.ok && row_width.error.unwrap().contains("row width"));
        let node = MeasSpec {
            analysis: Analysis::Tran,
            name: "bad".into(),
            unit: "V",
            signal: Signal {
                kind: SigKind::V,
                a: 99,
                b: 0,
            },
            op: Op::Stat(Stat::Max),
            window: Window::FULL,
        };
        let result = eval_tran(&[node], &[0.0], &[vec![0.0]]).swap_remove(0);
        assert!(!result.ok && result.error.unwrap().contains("out of range"));
    }

    /// A unit ramp sampled at 0.01 puts every requested level *exactly* on a
    /// sample, so the interpolated crossing is that sample's own time and the
    /// answer is exact — the tolerance is a float-comparison epsilon, not a
    /// "roughly right" band. It used to be `0.02` (a 100 000 000× margin), which
    /// is why `SLACK-100x-ramp` (0.02 → 2.0) survived the whole audit.
    #[test]
    fn when_and_rise_time() {
        let n = names(&["0", "out"]);
        let specs = parse_meas(
            ".meas tran t50 WHEN V(out)=0.5 RISE\n.meas tran tr TRIG V(out)=0.1 RISE TARG V(out)=0.9 RISE\n",
            &n,
        )
        .unwrap();
        let t: Vec<f64> = (0..=100).map(|i| i as f64 / 100.0).collect();
        let ov: Vec<Vec<f64>> = t.iter().map(|x| vec![0.0, *x]).collect();
        let r = eval_tran(&specs, &t, &ov);
        let get = |k: &str| r.iter().find(|x| x.name == k).unwrap().value;
        assert!((get("t50") - 0.5).abs() < 1e-12, "{}", get("t50"));
        assert!((get("tr") - 0.8).abs() < 1e-12, "{}", get("tr"));
        assert_eq!(r[0].unit, "s");
        assert_eq!(r[1].unit, "s");
    }

    #[test]
    fn td_filters_interpolated_crossing_time() {
        let result = result_for(
            ".meas tran value WHEN V(out)=0.5 RISE TD=0.9",
            &[0.0, 1.0],
            &[vec![0.0, 0.0, 0.0], vec![0.0, 1.0, 0.0]],
        );
        assert!(!result.ok && result.error.unwrap().contains("not found"));
    }

    #[test]
    fn crossing_sample_boundaries_and_directions() {
        let cases = [
            (
                ".meas tran value WHEN V(out)=0 RISE",
                vec![0.0, 1.0, 2.0],
                vec![0.0, 1.0, 2.0],
                Edge::Rise,
            ),
            (
                ".meas tran value WHEN V(out)=1 FALL",
                vec![0.0, 1.0, 2.0],
                vec![2.0, 1.0, 0.0],
                Edge::Fall,
            ),
            (
                ".meas tran value WHEN V(out)=0 RISE",
                vec![0.0, 1.0, 2.0],
                vec![-1.0, 0.0, 1.0],
                Edge::Rise,
            ),
            (
                ".meas tran value WHEN V(out)=0 FALL",
                vec![0.0, 1.0, 2.0],
                vec![1.0, 0.0, -1.0],
                Edge::Fall,
            ),
        ];
        for (source, times, values, _edge) in cases {
            let result = result_for(
                source,
                &times,
                &values
                    .iter()
                    .map(|value| vec![0.0, *value, 0.0])
                    .collect::<Vec<_>>(),
            );
            assert!(result.ok, "{source}: {result:?}");
        }
        let wrong_direction = result_for(
            ".meas tran value WHEN V(out)=0 RISE",
            &[0.0, 1.0],
            &[vec![0.0, 1.0, 0.0], vec![0.0, -1.0, 0.0]],
        );
        assert!(!wrong_direction.ok);
    }

    #[test]
    fn strict_measurement_parser() {
        let n = names(&["0", "out", "in"]);
        for source in [
            ".meas dc value MAX V(out)",
            ".meas tran value MAX V(out,in,extra)",
            ".meas tran value MAX V(out) trailing",
            ".meas tran value WHEN V(out)=0.5 SIDEWAYS",
            ".meas tran value TRIG V(out)=0.1 RISE TARG V(in)=0.9 RISE",
            ".meas ac value SLOPE vm(out) FROM 1k TO 2k",
            ".meas ac value SLOPE vdb(out) FROM 2k TO 1k",
            // A window on a form that has no signal of its own is refused with a
            // message that says so, not silently dropped (04-A9).
            ".meas tran value PARAM='2*vmax' FROM=1m TO=2m",
            ".meas tran value ASSERT vmax<2 ERROR=\"too high\" FROM=1m TO=2m",
            // `SLOPE` carries its own band, so `FROM=` must not be read as one.
            ".meas ac value SLOPE vdb(out) FROM=1k TO=2k",
            ".meas tran value PARAM=",
            ".meas tran value ASSERT ERROR=\"nothing to check\"",
            // A line with no operation at all is malformed, not a line to skip:
            // the whole point of the strict parser is that a typo cannot pass as
            // "no measurement asked for" (`P01`: `toks.len() < 4` → `< 3` used to
            // survive, because no test ever handed it a three-token line).
            ".meas tran",
            ".meas tran value",
            // A window bound twice is a deck mistake; the last one silently
            // winning would make the measurement mean something else.
            ".meas tran value MAX V(out) FROM=1m FROM=2m",
            ".meas tran value MAX V(out) TO=1m TO=2m",
            // A `SLOPE` band starts above zero: dB of |V| at 0 Hz is not a slope.
            ".meas ac value SLOPE vdb(out) FROM 0 TO 2k",
            // The transient-only forms do not answer an AC sweep, and saying so
            // beats a record read at the wrong axis.
            ".meas ac value WHEN V(out)=0.5 RISE",
            ".meas ac value FIND-AT V(out)=0.5",
            ".meas ac value INTEGRATE V(out)",
        ] {
            assert!(parse_meas(source, &n).is_err(), "accepted {source}");
        }
        for source in [
            ".meas ac value MAX Vdb(out)",
            ".meas ac value MIN vM(out)",
            ".meas ac value MAX VP(out,in)",
            // A window is valid on every form that has a signal (04-A9/04-B1).
            ".meas tran value PP V(out) FROM=0 TO=1",
            ".meas tran value MAX V(out) FROM=1m",
            ".meas tran value AVG V(out) TO=2m",
            ".meas tran value INTEGRATE V(out) FROM=1m TO=2m",
            ".meas tran value WHEN V(out)=0.5 RISE AT=2m",
            ".meas tran value FIND-AT V(out)=0.5 FALL",
            ".meas tran value PARAM='2*vmax'",
            ".meas tran value ASSERT vmax<2 ERROR=\"too high\"",
            ".meas ac value MAX vdb(out) FROM=1k TO=2k",
        ] {
            assert!(parse_meas(source, &n).is_ok(), "rejected {source}");
        }
    }

    #[test]
    fn measurement_results_never_serialize_non_finite_values() {
        for result in [
            result_for(".meas tran value MAX V(out)", &[], &[]),
            result_for(
                ".meas tran value RMS V(out)",
                &[0.0, 1.0],
                &[vec![0.0, f64::NAN, 0.0], vec![0.0, 1.0, 0.0]],
            ),
        ] {
            assert!(result.value.is_finite());
            let json = serde_json::to_string(&result.value).unwrap();
            assert!(!json.contains("null") && !json.contains("NaN") && !json.contains("inf"));
        }
    }

    /// Every rejection names the class it found, so a caller never has to guess
    /// which of "your deck is wrong" and "your record is wrong" happened.
    ///
    /// `gap7_psd_length_dc_removal_and_band_level` used to repeat the first
    /// three of these as bare `error.is_some()` checks (a duplicate of this
    /// test, which asserted only emptiness); the gap test now keeps only the
    /// cases this one does not have, and pins the messages here.
    #[test]
    fn psd_rejects_invalid_records() {
        let nonuniform = psd(&[0.0, 0.1, 0.3, 0.6, 1.0], &[0.0, 1.0, 0.0, -1.0, 0.0]);
        assert!(nonuniform.freqs.is_empty() && nonuniform.psd.is_empty());
        assert!(
            nonuniform
                .error
                .as_deref()
                .unwrap_or_default()
                .contains("uniformly spaced"),
            "{:?}",
            nonuniform.error
        );
        let short = psd(&[0.0, 1.0, 2.0], &[1.0, 2.0, 3.0]);
        assert_eq!(short.psd.len(), 0);
        assert!(
            short
                .error
                .as_deref()
                .unwrap_or_default()
                .contains("at least 4 samples, got 3"),
            "{:?}",
            short.error
        );
        let mismatch = psd(&[0.0, 1.0], &[1.0]);
        assert!(
            mismatch
                .error
                .as_deref()
                .unwrap_or_default()
                .contains("length mismatch: 2 != 1"),
            "{:?}",
            mismatch.error
        );
        // A record that runs backwards is not "uniformly spaced" either, and the
        // direction is the reason the record is unusable.
        let backwards = psd(&[0.0, 0.5, 0.25, 0.75, 1.0], &[0.0, 1.0, 0.0, -1.0, 0.0]);
        assert!(
            backwards
                .error
                .as_deref()
                .unwrap_or_default()
                .contains("increasing"),
            "{:?}",
            backwards.error
        );
    }

    #[test]
    fn psd_normalization_and_known_slopes() {
        let fs = 10_000.0;
        let n = 8192;
        let t: Vec<f64> = (0..n).map(|i| i as f64 / fs).collect();
        let tone: Vec<f64> = t
            .iter()
            .map(|x| (2.0 * std::f64::consts::PI * 500.0 * x).sin())
            .collect();
        let spectrum = psd(&t, &tone);
        assert!(spectrum.error.is_none());
        let (index, _) = spectrum
            .psd
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .unwrap();
        assert!((spectrum.freqs[index] - 500.0).abs() <= spectrum.df * 2.0);
        let mean = tone.iter().sum::<f64>() / n as f64;
        let variance = tone.iter().map(|value| (value - mean).powi(2)).sum::<f64>() / n as f64;
        let energy = spectrum.psd.iter().sum::<f64>() * spectrum.df;
        assert!(
            (energy / variance - 1.0).abs() < 1e-3,
            "energy={energy}, variance={variance}"
        );

        let mut seed = 12345u64;
        let mut random = move || {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ((seed >> 33) as f64 / (1u64 << 31) as f64) - 0.5
        };
        let white: Vec<f64> = (0..n).map(|_| random()).collect();
        let white_spectrum = psd(&t, &white);
        let (white_slope, _, bins) = spectral_slope(&white_spectrum, 100.0, 3000.0, 8);
        assert!(
            white_slope.abs() < 2.0 && bins >= 4,
            "white slope {white_slope}"
        );

        let mut pink = vec![0.0; n];
        for k in 1..400 {
            let frequency = 20.0 * k as f64;
            if frequency > 3000.0 {
                break;
            }
            let amplitude = 1.0 / frequency.sqrt();
            let phase = random() * std::f64::consts::PI;
            for (index, time) in t.iter().enumerate() {
                pink[index] +=
                    amplitude * (2.0 * std::f64::consts::PI * frequency * time + phase).sin();
            }
        }
        let pink_spectrum = psd(&t, &pink);
        let (pink_slope, r2, bins) = spectral_slope(&pink_spectrum, 100.0, 2000.0, 8);
        assert!(
            (pink_slope + 10.0).abs() < 3.0 && r2 > 0.95 && bins >= 4,
            "pink slope {pink_slope}, R²={r2}"
        );
    }

    #[test]
    fn pure_tone_has_low_slope_fit_quality_in_its_band() {
        let fs = 10_000.0;
        let n = 10_000;
        let t: Vec<f64> = (0..n).map(|i| i as f64 / fs).collect();
        let tone: Vec<f64> = t
            .iter()
            .map(|x| (2.0 * std::f64::consts::PI * 500.0 * x).sin())
            .collect();
        let spectrum = psd(&t, &tone);
        let fit = spectral_slope_checked(&spectrum, 100.0, 1000.0, 10);
        assert!(fit.bins >= 4 && fit.r2 < 0.7, "{fit:?}");
        assert_eq!(fit.warning, SlopeWarning::ToneLike);
    }

    #[test]
    fn trig_targ_edges_are_optional_on_both_sides() {
        let n = names(&["0", "out"]);
        // SPICE allows the RISE/FALL qualifier to be left out on either side.
        for source in [
            ".meas tran tr TRIG V(out)=0.1 TARG V(out)=0.9\n",
            ".meas tran tr TRIG V(out)=0.1 RISE TARG V(out)=0.9\n",
            ".meas tran tr TRIG V(out)=0.1 TARG V(out)=0.9 RISE\n",
        ] {
            let specs = parse_meas(source, &n).expect(source);
            assert_eq!(specs.len(), 1, "{source}");
        }
        let t: Vec<f64> = (0..=100).map(|i| i as f64 / 100.0).collect();
        let ov: Vec<Vec<f64>> = t.iter().map(|x| vec![0.0, *x]).collect();
        let result = result_for(".meas tran tr TRIG V(out)=0.1 TARG V(out)=0.9", &t, &ov);
        assert!(result.ok, "{result:?}");
        assert!((result.value - 0.8).abs() < 1e-12, "{}", result.value);
        assert_eq!(result.unit, "s");
    }

    #[test]
    fn when_qualifiers_are_all_optional() {
        let n = names(&["0", "out"]);
        let specs = parse_meas(".meas tran t WHEN V(out)=0.5\n", &n).expect("bare WHEN");
        assert!(matches!(
            specs[0].op,
            Op::When {
                edge: Edge::Any,
                td: None,
                ..
            }
        ));
        let t = [0.0, 1.0];
        let rows = [vec![0.0, 0.0, 0.0], vec![0.0, 1.0, 0.0]];
        let result = result_for(".meas tran t WHEN V(out)=0.5", &t, &rows);
        assert!(result.ok, "{result:?}");
        assert!((result.value - 0.5).abs() < 1e-12, "{}", result.value);
        assert_eq!(result.unit, "s");
    }

    #[test]
    fn rejected_forms_explain_what_is_supported() {
        let n = names(&["0", "out"]);
        let err = parse_meas(".meas tran x NOISEMEAS V(out)", &n).unwrap_err();
        assert!(
            err.starts_with("unsupported measurement 'NOISEMEAS'"),
            "{err}"
        );
        assert!(err.contains("WHEN") && err.contains("SLOPE"), "{err}");
        assert!(err.contains("FROM="), "{err}");
        let level = parse_meas(".meas tran x FIND V(out) AT=1", &n).unwrap_err();
        assert!(level.contains("V(out)=2.5"), "{level}");
        let td = parse_meas(".meas tran x TRIG V(out)=1 TD=1n TARG V(out)=2", &n).unwrap_err();
        assert!(td.contains("TD= is not supported in TRIG/TARG"), "{td}");
        let counted =
            parse_meas(".meas tran x TRIG V(out)=1 RISE=2 TARG V(out)=2", &n).unwrap_err();
        assert!(counted.contains("occurrence counts"), "{counted}");
        // The bare form must not be blamed for a malformed level any more.
        let bare = parse_meas(".meas tran x WHEN", &n).unwrap_err();
        assert!(
            bare.contains("WHEN needs 'V(out)=level [RISE|FALL] [TD=<t>] [AT=<t>]'"),
            "{bare}"
        );
        // A window written the wrong way is named as such, not as a second
        // signal (04-A9).
        let window = parse_meas(".meas tran x AVG V(out) FROM 1m", &n).unwrap_err();
        assert!(window.contains("FROM=<t> TO=<t>"), "{window}");
        // An unsupported window names the window it cannot honour.
        let on_param = parse_meas(".meas tran x PARAM='1' FROM=1m", &n).unwrap_err();
        assert!(on_param.contains("window"), "{on_param}");
        let on_slope = parse_meas(".meas ac x SLOPE vdb(out) FROM=1 TO=2", &n).unwrap_err();
        assert!(on_slope.contains("FROM f1 TO f2"), "{on_slope}");
    }

    #[test]
    fn measurement_units_follow_the_form() {
        let n = names(&["0", "out"]);
        let units = |source: &str| parse_meas(source, &n).expect(source)[0].unit;
        assert_eq!(units(".meas tran a MAX V(out)"), "V");
        assert_eq!(units(".meas tran a MAX vdb(out)"), "dB");
        assert_eq!(units(".meas tran a MIN vp(out)"), "deg");
        assert_eq!(units(".meas tran a WHEN V(out)=1 RISE"), "s");
        assert_eq!(
            units(".meas tran a TRIG V(out)=1 RISE TARG V(out)=2 RISE"),
            "s"
        );
        assert_eq!(units(".meas ac a SLOPE vdb(out) FROM 1k TO 10k"), "dB/oct");
    }

    /// A tone *above* the fit band must not drag the slope: the bins are closed
    /// at `f_hi`, so a flat (white) band still fits flat.
    #[test]
    fn slope_band_ignores_power_above_f_hi() {
        let fs = 10_000.0;
        let n = 65_536;
        let t: Vec<f64> = (0..n).map(|i| i as f64 / fs).collect();
        let mut seed = 12345u64;
        let mut random = move || {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ((seed >> 33) as f64 / (1u64 << 31) as f64) - 0.5
        };
        let white: Vec<f64> = (0..n).map(|_| random()).collect();
        let mut y: Vec<f64> = white;
        for (index, time) in t.iter().enumerate() {
            y[index] += 3.0 * (2.0 * std::f64::consts::PI * 4000.0 * time).sin();
        }
        let spectrum = psd(&t, &y);
        let (slope, _, bins) = spectral_slope(&spectrum, 100.0, 1000.0, 10);
        assert_eq!(bins, 10);
        assert!(
            slope.abs() < 2.0,
            "out-of-band tone tilted the slope: {slope}"
        );
    }

    #[test]
    fn ac_slope_from_the_first_sweep_point_does_not_overflow() {
        // `target == x[0]` used to leave a zero partition index and panic with
        // "attempt to subtract with overflow" in a debug build.
        assert_eq!(
            interpolate_log(&[1.0, 2.0, 4.0], &[10.0, 20.0, 40.0], 1.0),
            Some(10.0)
        );
        assert_eq!(
            interpolate_log(&[1.0, 2.0, 4.0], &[10.0, 20.0, 40.0], 4.0),
            Some(40.0)
        );
        assert_eq!(
            interpolate_log(&[1.0, 2.0, 4.0], &[10.0, 20.0, 40.0], 2.0),
            Some(20.0)
        );
        assert_eq!(
            interpolate_log(&[1.0, 2.0, 4.0], &[10.0, 20.0, 40.0], 5.0),
            None
        );

        let freqs: Vec<f64> = (0..20)
            .map(|k| 1.0 * (1e6f64).powf(k as f64 / 19.0))
            .collect();
        let rows: Vec<Vec<Cx>> = freqs
            .iter()
            .map(|f| vec![Cx::ZERO, Cx::new(1.0 / f, 0.0)])
            .collect();
        let specs =
            parse_meas(".meas ac sl SLOPE vdb(out) FROM 1 TO 100\n", &["0", "out"]).unwrap();
        let result = eval_ac(&specs, &freqs, &rows).swap_remove(0);
        assert!(result.ok, "{result:?}");
        // 1/f over a decade is exactly -20 dB/decade == -6.0206 dB/octave.
        assert!(
            (result.value + 6.0205999133).abs() < 1e-6,
            "{}",
            result.value
        );
    }

    #[test]
    fn invalid_slope_band_is_not_a_zero_success() {
        let short = psd(&[0.0, 1.0, 2.0], &[1.0, 2.0, 3.0]);
        assert_eq!(spectral_slope(&short, 0.0, 100.0, 10), (0.0, 0.0, 0));
        let invalid = spectral_slope(&short, -1.0, f64::NAN, 10);
        assert_eq!(invalid, (0.0, 0.0, 0));
    }

    #[test]
    fn ac_slope_interpolates_log_frequency() {
        let freqs: Vec<f64> = vec![1000.0, 2000.0, 4000.0, 8000.0, 16000.0, 32000.0, 64000.0];
        let first_order: Vec<Vec<Cx>> = freqs
            .iter()
            .map(|frequency| vec![Cx::ZERO, Cx::new((frequency / 1000.0).powf(-0.5), 0.0)])
            .collect();
        let second_order: Vec<Vec<Cx>> = freqs
            .iter()
            .map(|frequency| vec![Cx::ZERO, Cx::new((frequency / 1000.0).powf(-1.0), 0.0)])
            .collect();
        let specs = parse_meas(
            ".meas ac sl SLOPE vdb(out) FROM 3000 TO 30000\n",
            &["0", "out"],
        )
        .unwrap();
        let first = eval_ac(&specs, &freqs, &first_order).swap_remove(0);
        let second = eval_ac(&specs, &freqs, &second_order).swap_remove(0);
        assert!(first.ok && second.ok, "{first:?} {second:?}");
        assert!((first.value + 3.0102999566).abs() < 1e-9, "{}", first.value);
        assert!(
            (second.value + 6.0205999133).abs() < 1e-9,
            "{}",
            second.value
        );
    }

    /// Every unusable sweep is named by *its own* reason.
    ///
    /// The non-finite-frequency case used to be handed a two-point sweep with a
    /// one-row record, so it failed on the length check and never reached the
    /// frequency guard: the assertion passed for the wrong reason, and dropping
    /// the guard (`P26`) survived.
    #[test]
    fn ac_slope_rejects_invalid_sweeps() {
        let specs = parse_meas(
            ".meas ac sl SLOPE vdb(out) FROM 3000 TO 30000\n",
            &["0", "out"],
        )
        .unwrap();
        let two_rows = vec![
            vec![Cx::ZERO, Cx::new(1.0, 0.0)],
            vec![Cx::ZERO, Cx::new(1.0, 0.0)],
        ];
        let mut reasons = Vec::new();
        for freqs in [
            vec![f64::NAN, 1000.0],
            vec![0.0, 1000.0],
            vec![-1000.0, 1000.0],
            vec![2000.0, 1000.0],
            vec![1000.0, 1000.0],
        ] {
            let result = eval_ac(&specs, &freqs, &two_rows).swap_remove(0);
            assert!(!result.ok, "{freqs:?} was measured: {result:?}");
            reasons.push(result.error.expect("a reason is mandatory"));
        }
        for reason in &reasons {
            assert!(
                reason.contains("finite, positive, and increasing"),
                "{reason}"
            );
        }
        let mismatch = eval_ac(&specs, &[1000.0, 2000.0], &two_rows[..1]).swap_remove(0);
        assert!(!mismatch.ok && mismatch.error.unwrap().contains("length mismatch"));
        let outside = parse_meas(
            ".meas ac sl SLOPE vdb(out) FROM 3000 TO 300000\n",
            &["0", "out"],
        )
        .unwrap();
        let result = eval_ac(&outside, &freqs_for_slope(), &rows_for_slope()).swap_remove(0);
        assert!(!result.ok && result.error.unwrap().contains("outside"));
    }

    fn freqs_for_slope() -> Vec<f64> {
        vec![1000.0, 2000.0, 4000.0, 8000.0, 16000.0, 32000.0, 64000.0]
    }

    fn rows_for_slope() -> Vec<Vec<Cx>> {
        freqs_for_slope()
            .iter()
            .map(|frequency| vec![Cx::ZERO, Cx::new(1.0 / frequency, 0.0)])
            .collect()
    }
}

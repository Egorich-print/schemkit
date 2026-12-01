//! Native import of KiCAD schematics (`.kicad_sch`, KiCAD 6/7/8/9/10
//! S-expression format) into a SchemKit [`Project`].
//!
//! Connectivity is reconstructed geometrically: pins, wire endpoints, junctions
//! and net labels share a coordinate in sheet space, so we union points that
//! coincide into nets. Component kind + value are taken from the symbol's
//! `lib_id`/`Reference` and `Value` properties.
//!
//! Power symbols are handled specially: ground symbols (`power:GND*`) become the
//! reference net `0`, while rail symbols (`power:+12V`, `power:-12V`, ...) name
//! the net they sit on (e.g. net `+12V`) instead of shorting it to ground.
//! `PWR_FLAG` markers are ignored.
//!
//! KiCAD 9/10 store only pin UUIDs in placed symbols; pin coordinates come from
//! `lib_symbols` and are transformed into sheet space (rotation + mirror, with
//! the library Y axis inverted).
//!
//! Scope: passive R/C/L, diodes, independent V/I sources, ground, BJTs,
//! MOSFETs, and a small set of explicitly modeled macro parts.

use crate::project::{ComponentKind, NetLabel, Project, ProjectComponent, Shape};
use crate::schematic::SourceWaveform;
use crate::unit::parse_value;
use std::collections::HashMap;

// ---------------------------------------------------------------------------
// S-expression parser (KiCAD dialect: atoms, quoted strings, lists).
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub(crate) enum Sexpr {
    Atom(String),
    List(Vec<Sexpr>),
}

const MAX_SEXPR_DEPTH: usize = 256;

pub(crate) fn parse_sexprs(s: &str) -> Result<Vec<Sexpr>, String> {
    // A file touched by an editor that writes a UTF-8 BOM would otherwise fail
    // the root check with a confusing "expected kicad_sch root".
    let s = s.strip_prefix('\u{feff}').unwrap_or(s);
    let chars: Vec<char> = s.chars().collect();
    let mut pos = 0;
    let mut out = Vec::new();
    while pos < chars.len() {
        let (node, p) = parse_one_depth(&chars, pos, 0)?;
        if let Some(n) = node {
            out.push(n);
        }
        pos = p;
    }
    Ok(out)
}

fn skip_ws(chars: &[char], mut pos: usize) -> usize {
    while pos < chars.len() {
        let c = chars[pos];
        if c.is_whitespace() || c == ';' {
            if c == ';' {
                while pos < chars.len() && chars[pos] != '\n' {
                    pos += 1;
                }
                continue;
            }
            pos += 1;
        } else {
            break;
        }
    }
    pos
}

fn parse_one_depth(
    chars: &[char],
    start: usize,
    depth: usize,
) -> Result<(Option<Sexpr>, usize), String> {
    let pos = skip_ws(chars, start);
    if pos >= chars.len() {
        return Ok((None, pos));
    }
    if chars[pos] == '(' {
        if depth >= MAX_SEXPR_DEPTH {
            return Err(format!("maximum nesting depth {MAX_SEXPR_DEPTH} exceeded"));
        }
        let mut items = Vec::new();
        let mut i = pos + 1;
        loop {
            let p = skip_ws(chars, i);
            if p >= chars.len() {
                return Err("unterminated list".into());
            }
            if chars[p] == ')' {
                i = p + 1;
                break;
            }
            let (node, np) = parse_one_depth(chars, p, depth + 1)?;
            if let Some(n) = node {
                items.push(n);
            }
            i = np;
        }
        Ok((Some(Sexpr::List(items)), i))
    } else if chars[pos] == ')' {
        Err("unexpected )".into())
    } else if chars[pos] == '"' {
        let mut i = pos + 1;
        let mut s = String::new();
        while i < chars.len() {
            match chars[i] {
                '"' => return Ok((Some(Sexpr::Atom(s)), i + 1)),
                '\\' if i + 1 < chars.len() && matches!(chars[i + 1], '"' | '\\') => {
                    s.push(chars[i + 1]);
                    i += 2;
                }
                c => {
                    s.push(c);
                    i += 1;
                }
            }
        }
        Err("unterminated quoted string".into())
    } else {
        let mut i = pos;
        while i < chars.len() && !chars[i].is_whitespace() && chars[i] != '(' && chars[i] != ')' {
            i += 1;
        }
        let tok: String = chars[pos..i].iter().collect();
        Ok((Some(Sexpr::Atom(tok)), i))
    }
}

impl Sexpr {
    pub(crate) fn as_list(&self) -> Option<&Vec<Sexpr>> {
        if let Sexpr::List(v) = self {
            Some(v)
        } else {
            None
        }
    }
    pub(crate) fn head(&self) -> Option<&str> {
        match self {
            Sexpr::List(v) => v.first().and_then(|x| x.as_atom()),
            _ => None,
        }
    }
    pub(crate) fn as_atom(&self) -> Option<&str> {
        if let Sexpr::Atom(s) = self {
            Some(s)
        } else {
            None
        }
    }
}

/// Recursively collect all sub-lists whose head matches `name`.
fn collect<'a>(node: &'a Sexpr, name: &str, out: &mut Vec<&'a Sexpr>) {
    if let Sexpr::List(items) = node {
        if items.first().and_then(|x| x.as_atom()) == Some(name) {
            out.push(node);
        }
        for c in items {
            collect(c, name, out);
        }
    }
}

/// Find the first direct child list with the given head.
pub(crate) fn child<'a>(node: &'a Sexpr, name: &str) -> Option<&'a Sexpr> {
    let list = node.as_list()?;
    list.iter().find(|c| c.head() == Some(name))
}

/// Search the whole subtree for the first list with the given head.
pub(crate) fn find_deep<'a>(node: &'a Sexpr, name: &str) -> Option<&'a Sexpr> {
    let mut out = Vec::new();
    collect(node, name, &mut out);
    out.into_iter().next()
}

/// Collect only top-level *placed* symbols (those directly under the root or a
/// `sheet`). We must not recurse into a `symbol`'s own subtree, because KiCAD 8
/// nests the instance geometry inside `instances/project/symbol`, which would
/// otherwise be double-counted as a second `symbol`.
fn collect_placed_symbols<'a>(node: &'a Sexpr, out: &mut Vec<&'a Sexpr>) {
    if let Sexpr::List(items) = node {
        for c in items {
            match c.head() {
                Some("symbol") => out.push(c),
                Some("sheet") => collect_placed_symbols(c, out),
                _ => {}
            }
        }
    }
}

fn parse_number(s: &str) -> Option<f64> {
    let t = s.trim();
    if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        return i64::from_str_radix(hex, 16).ok().map(|value| value as f64);
    }
    t.parse::<f64>().ok().filter(|value| value.is_finite())
}

pub(crate) fn list_at(node: &Sexpr) -> Option<(f64, f64)> {
    let l = node.as_list()?;
    if l.len() < 3 {
        return None;
    }
    let x = parse_number(l[1].as_atom()?)?;
    let y = parse_number(l[2].as_atom()?)?;
    Some((x, y))
}

pub(crate) fn prop_value(node: &Sexpr, key: &str) -> Option<String> {
    // (property "Value" "1k" ...)
    let l = node.as_list()?;
    if l.first().and_then(|x| x.as_atom()) != Some("property") {
        return None;
    }
    if l.get(1).and_then(|x| x.as_atom()) == Some(key) {
        return l.get(2).and_then(|x| x.as_atom()).map(|s| s.to_string());
    }
    None
}

// ---------------------------------------------------------------------------
// Coordinate registry: coincident points share a union-find index.
// ---------------------------------------------------------------------------

const GRID: f64 = 1000.0;

#[derive(Default)]
struct PointRegistry {
    index_of: HashMap<(i64, i64), usize>,
    parent: Vec<usize>,
}

impl PointRegistry {
    fn key(x: f64, y: f64) -> (i64, i64) {
        ((x * GRID).round() as i64, (y * GRID).round() as i64)
    }

    fn add(&mut self, x: f64, y: f64) -> usize {
        let k = Self::key(x, y);
        if let Some(&i) = self.index_of.get(&k) {
            return i;
        }
        let i = self.parent.len();
        self.parent.push(i);
        self.index_of.insert(k, i);
        i
    }

    fn root(&mut self, mut a: usize) -> usize {
        while self.parent[a] != a {
            self.parent[a] = self.parent[self.parent[a]];
            a = self.parent[a];
        }
        a
    }

    fn union(&mut self, a: usize, b: usize) {
        let ra = self.root(a);
        let rb = self.root(b);
        if ra != rb {
            self.parent[ra] = rb;
        }
    }

    fn union_xy(&mut self, p: (f64, f64), q: (f64, f64)) {
        let a = self.add(p.0, p.1);
        let b = self.add(q.0, q.1);
        self.union(a, b);
    }
}

fn point_on_segment(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> bool {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    if len2 <= 1e-12 {
        return ((p.0 - a.0).powi(2) + (p.1 - a.1).powi(2)).sqrt() <= 1e-6;
    }
    let cross = (p.0 - a.0) * dy - (p.1 - a.1) * dx;
    let dot = (p.0 - a.0) * dx + (p.1 - a.1) * dy;
    cross.abs() <= 1e-6 * len2.sqrt() && (-1e-6..=len2 + 1e-6).contains(&dot)
}

// ---------------------------------------------------------------------------
// KiCAD -> Project
// ---------------------------------------------------------------------------

struct PinPt {
    x: f64,
    y: f64,
}

struct KicadSymbol {
    lib_id: String,
    reference: String,
    unit: i64,
    value: String,
    at: (f64, f64),
    /// Rotation of the placed instance in degrees, as written in the file.
    angle: f64,
    pins: Vec<PinPt>,
    /// Pin name per entry in `pins` (e.g. `"+"`, `"-"`, `"~"`, `"K"`, `"GND"`).
    pin_names: Vec<String>,
    pin_nums: Vec<String>,
    /// Symbol graphics (transformed to sheet coordinates).
    shapes: Vec<Shape>,
    model_properties: HashMap<String, String>,
    /// Pins the symbol hides: `(number, name, electrical type, placed)`. A
    /// hidden pin is invisible on the sheet, so whatever the importer infers
    /// about its net cannot be checked by looking at the schematic.
    hidden_pins: Vec<(String, String, String, bool)>,
    /// True when this is a `power:` symbol (ground / rail / flag).
    is_power: bool,
    is_ground: bool,
    /// Net name this power symbol enforces (`"0"` for grounds, e.g. `"+12V"`
    /// for rails). `None` for power symbols that should not rename the net.
    net_override: Option<String>,
    /// `(parent lib id)` when the library definition is `(extends "…")`. The
    /// pins the parent holds are not in this definition, so a placed instance
    /// that carries UUIDs only (the KiCAD 8 form) cannot be resolved — see
    /// decision 03-D4.
    extends: Option<String>,
    /// Pins with more than one logical function: `(number, name, [alternate…])`.
    /// Only the primary name is modelled, so this is a fact the report has to
    /// carry (03-B5).
    alternate_functions: Vec<(String, String, Vec<String>)>,
    /// The library's own `Sim.Pins` declaration, `"W=wiper 1=r0 3=r1"` — the
    /// file states the roles, so guessing them from position is a fallback, not
    /// the answer (03-B3).
    sim_pins: Option<String>,
    /// How many `(symbol …)` geometry blocks sit under `instances`. More than one
    /// means `find_deep` picked one of several and the rest were discarded —
    /// see the measurement on `extract_symbol`.
    competing_geometry: usize,
    /// Placed pins that had neither a coordinate of their own nor a library
    /// definition to resolve one from. Non-zero only for a symbol whose library
    /// entry is incomplete — an `(extends …)` chain that was not expanded.
    dropped_pins: usize,
    /// The placement flags KiCAD writes on every placed symbol; each says
    /// something a reader acts on (03-A13 / decision 03-D3). The defaults are
    /// the *sensible* ones rather than KiCAD's own, and they differ: `dnp` and
    /// `exclude_from_sim` default to **no** — an absent flag means the part is
    /// fitted and simulated, and KiCAD only writes the flag to turn that off.
    /// `in_bom` and `on_board` default to **yes**.
    flags: SymbolFlags,
    sense: String,
}

/// The four KiCAD placement flags that change what a part *is* rather than what
/// it is called. All default to `yes`.
#[derive(Debug, Clone, Copy, Default)]
struct SymbolFlags {
    dnp: bool,
    in_bom: bool,
    exclude_from_sim: bool,
    on_board: bool,
}

impl SymbolFlags {
    /// Read them off a placed symbol. A missing `(dnp …)` means `yes`: that is
    /// what KiCAD writes, and a part that is populated and simulated unless the
    /// file says otherwise is the only safe reading.
    fn of(sym: &Sexpr) -> Self {
        let flag = |name: &str| -> Option<bool> {
            child(sym, name)
                .and_then(|n| n.as_list())
                .and_then(|v| v.get(1))
                .and_then(|x| x.as_atom())
                .and_then(|a| match a {
                    "yes" => Some(true),
                    "no" => Some(false),
                    _ => None,
                })
        };
        SymbolFlags {
            dnp: flag("dnp").unwrap_or(false),
            in_bom: flag("in_bom").unwrap_or(true),
            exclude_from_sim: flag("exclude_from_sim").unwrap_or(false),
            on_board: flag("on_board").unwrap_or(true),
        }
    }
}

/// If the symbol is a power symbol, return the net it names:
/// `Some(Some("0"))` for grounds, `Some(Some("+12V"))` for rails,
/// `Some(None)` for flags, `None` for ordinary components.
///
/// **Why the namespace alone is not enough.** KiCAD's *rescue* feature
/// renames a symbol it can no longer find in its library: `power:GND` becomes
/// `<project>-rescue:GND-power`, so a `power:` prefix test stops recognising
/// the ground. The importer then lost node `0` and answered a resistive
/// divider with `0 = 0 V, N0 = +2.5 V, N1 = -2.5 V` at exit 0 — a plausible
/// looking number that is physically wrong, because the ground had silently
/// become an arbitrary floating node.
///
/// KiCAD writes the real marker `(power)` into the symbol's `lib_symbols`
/// entry, and it survives the rescue rename (measured on the 19 KiCAD 10
/// projects shipped as templates: 91 library symbols, 55 carry `(power)`, and
/// the rule `marker => power symbol` has no false positive there — the four
/// markers outside the `power:` namespace are all rescue power symbols, while
/// all 51 `power:` symbols carry the marker). `kicad-cli 10.0.6` reads the
/// marker too: it names the net `GND` for both `power:GND` and
/// `<project>-rescue:GND-power`.
///
/// The namespace is kept as a fallback for sheets whose `lib_symbols` carry no
/// marker at all — hand-written and KiCAD 6/7 files place the symbol without
/// a library entry — so nothing that used to import stops importing. A symbol
/// that has a library entry but no marker is *not* a power symbol, whatever
/// its namespace says.
fn power_net(lib_id: &str, value: &str, marked_power: bool) -> Option<Option<String>> {
    let in_power_namespace = lib_id
        .split_once(':')
        .is_some_and(|(namespace, _)| namespace.eq_ignore_ascii_case("power"));
    if !marked_power && !in_power_namespace {
        return None;
    }
    let v = value.trim();
    if v.is_empty() || v.eq_ignore_ascii_case("PWR_FLAG") {
        return Some(None);
    }
    // Grounds keep their own symbol name for now; the primary ground symbol is
    // remapped to the SPICE reference "0" once all symbols are known (a design
    // can have several grounds, e.g. GNDA/GNDD tied by a net tie).
    Some(Some(v.to_string()))
}

fn mirror_of(sym: &Sexpr) -> Option<char> {
    child(sym, "mirror")
        .and_then(|m| m.as_list())
        .and_then(|v| v.get(1))
        .and_then(|x| x.as_atom())
        .and_then(|s| s.chars().next())
}

/// Parse the unit number out of a library sub-symbol name like `R_1_1`.
fn parse_sub_unit(name: &str) -> Option<i64> {
    let parts: Vec<&str> = name.rsplit('_').collect();
    if parts.len() >= 2 {
        parts[1].parse().ok()
    } else {
        None
    }
}

/// A pin of a library symbol.
struct LibPin {
    num: String,
    name: String,
    at: (f64, f64),
    angle: f64,
    length: f64,
    /// KiCAD electrical type: `power_in`, `power_out`, `input`, …
    etype: String,
    /// Hidden pin: invisible on the sheet, so nothing can wire it.
    hidden: bool,
}

/// Collect the pins of a library symbol that belong to `want` unit (unit `0`
/// means "common to all units").
fn collect_lib_pins(node: &Sexpr, unit_ctx: i64, want: i64, out: &mut Vec<LibPin>) {
    let items = match node.as_list() {
        Some(v) => v,
        None => return,
    };
    let head = items.first().and_then(|x| x.as_atom());
    if head == Some("pin") {
        if unit_ctx != 0 && unit_ctx != want {
            return;
        }
        let num = items.iter().find_map(|c| {
            if c.head() == Some("number") {
                c.as_list().and_then(|v| v.get(1)).and_then(|x| x.as_atom())
            } else {
                None
            }
        });
        let nm = items
            .iter()
            .find_map(|c| {
                if c.head() == Some("name") {
                    c.as_list().and_then(|v| v.get(1)).and_then(|x| x.as_atom())
                } else {
                    None
                }
            })
            .unwrap_or("");
        let at_node = child(node, "at");
        let at = at_node.and_then(list_at);
        let angle = at_node
            .and_then(|n| n.as_list())
            .and_then(|v| v.get(3))
            .and_then(|x| x.as_atom())
            .and_then(|x| x.parse::<f64>().ok())
            .unwrap_or(0.0);
        let length = child(node, "length")
            .and_then(|l| l.as_list())
            .and_then(|v| v.get(1))
            .and_then(|x| x.as_atom())
            .and_then(|x| x.parse::<f64>().ok())
            .unwrap_or(0.0);
        if let (Some(num), Some(at)) = (num, at) {
            out.push(LibPin {
                num: num.to_string(),
                name: nm.to_string(),
                at,
                angle,
                length,
                etype: items
                    .get(1)
                    .and_then(|x| x.as_atom())
                    .unwrap_or("unspecified")
                    .to_string(),
                hidden: items.iter().any(|c| c.as_atom() == Some("hide")),
            });
        }
    }
    for c in items {
        let mut next = unit_ctx;
        if c.head() == Some("symbol") {
            if let Some(nm) = c.as_list().and_then(|v| v.get(1)).and_then(|x| x.as_atom()) {
                next = parse_sub_unit(nm).unwrap_or(0);
            }
        }
        collect_lib_pins(c, next, want, out);
    }
}

fn num_child(node: &Sexpr, name: &str, idx: usize) -> Option<f64> {
    child(node, name)?
        .as_list()?
        .get(idx)?
        .as_atom()?
        .parse::<f64>()
        .ok()
}

fn stroke_width(el: &Sexpr) -> f64 {
    child(el, "stroke")
        .and_then(|s| child(s, "width"))
        .and_then(|w| w.as_list())
        .and_then(|v| v.get(1))
        .and_then(|x| x.as_atom())
        .and_then(|x| x.parse::<f64>().ok())
        .unwrap_or(0.254)
}

fn filled(el: &Sexpr) -> bool {
    child(el, "fill")
        .and_then(|f| child(f, "type"))
        .and_then(|t| t.as_list())
        .and_then(|v| v.get(1))
        .and_then(|x| x.as_atom())
        .map(|t| t != "none")
        .unwrap_or(false)
}

/// Sample an arc (through `start`, `mid`, `end`) into a polyline.
fn arc_points(a: (f64, f64), m: (f64, f64), e: (f64, f64), n: usize) -> Vec<(f64, f64)> {
    let (ax, ay) = a;
    let (bx, by) = m;
    let (cx, cy) = e;
    let d = 2.0 * (ax * (by - cy) + bx * (cy - ay) + cx * (ay - by));
    if d.abs() < 1e-9 {
        return vec![a, e];
    }
    let ux = ((ax * ax + ay * ay) * (by - cy)
        + (bx * bx + by * by) * (cy - ay)
        + (cx * cx + cy * cy) * (ay - by))
        / d;
    let uy = ((ax * ax + ay * ay) * (cx - bx)
        + (bx * bx + by * by) * (ax - cx)
        + (cx * cx + cy * cy) * (bx - ax))
        / d;
    let r = ((ax - ux).powi(2) + (ay - uy).powi(2)).sqrt();
    let ang = |p: (f64, f64)| (p.1 - uy).atan2(p.0 - ux);
    let a0 = ang(a);
    let a1 = ang(e);
    let am = ang(m);
    // Ensure we sweep through the mid point.
    let norm = |mut x: f64| {
        while x < 0.0 {
            x += 2.0 * std::f64::consts::PI;
        }
        while x >= 2.0 * std::f64::consts::PI {
            x -= 2.0 * std::f64::consts::PI;
        }
        x
    };
    let mut sweep = norm(a1 - a0);
    if !(norm(am - a0) <= sweep) {
        sweep -= 2.0 * std::f64::consts::PI;
    }
    (0..=n)
        .map(|i| {
            let t = a0 + sweep * (i as f64 / n as f64);
            (ux + r * t.cos(), uy + r * t.sin())
        })
        .collect()
}

/// Collect the graphic primitives of a library symbol for `want` unit, already
/// transformed into sheet coordinates.
fn collect_lib_shapes(
    node: &Sexpr,
    unit_ctx: i64,
    want: i64,
    at: (f64, f64),
    angle: f64,
    mirror: Option<char>,
    out: &mut Vec<Shape>,
) {
    let items = match node.as_list() {
        Some(v) => v,
        None => return,
    };
    let head = items.first().and_then(|x| x.as_atom()).unwrap_or("");
    let in_unit = unit_ctx == 0 || unit_ctx == want;
    let tp = |p: (f64, f64)| {
        let (x, y) = place_pin(p.0, p.1, at, angle, mirror);
        [x, y]
    };
    match head {
        "rectangle" if in_unit => {
            if let (Some(s), Some(e)) = (
                child(node, "start").and_then(list_at),
                child(node, "end").and_then(list_at),
            ) {
                let w = stroke_width(node);
                out.push(Shape::Poly {
                    pts: vec![
                        tp((s.0, s.1)),
                        tp((e.0, s.1)),
                        tp((e.0, e.1)),
                        tp((s.0, e.1)),
                    ],
                    fill: filled(node),
                    width: w,
                });
            }
            return;
        }
        "polyline" if in_unit => {
            if let Some(pts) = child(node, "pts").and_then(|p| p.as_list()) {
                let poly: Vec<[f64; 2]> = pts
                    .iter()
                    .filter(|c| c.head() == Some("xy"))
                    .filter_map(list_at)
                    .map(tp)
                    .collect();
                if poly.len() >= 2 {
                    out.push(Shape::Poly {
                        pts: poly,
                        fill: filled(node),
                        width: stroke_width(node),
                    });
                }
            }
            return;
        }
        "circle" if in_unit => {
            if let (Some(c), Some(r)) = (
                child(node, "center").and_then(list_at),
                num_child(node, "radius", 1),
            ) {
                out.push(Shape::Circle {
                    c: tp(c),
                    r,
                    fill: filled(node),
                    width: stroke_width(node),
                });
            }
            return;
        }
        "arc" if in_unit => {
            if let (Some(s), Some(m), Some(e)) = (
                child(node, "start").and_then(list_at),
                child(node, "mid").and_then(list_at),
                child(node, "end").and_then(list_at),
            ) {
                let pts = arc_points(s, m, e, 16).into_iter().map(tp).collect();
                out.push(Shape::Poly {
                    pts,
                    fill: filled(node),
                    width: stroke_width(node),
                });
            }
            return;
        }
        _ => {}
    }
    for c in items {
        let mut next = unit_ctx;
        if c.head() == Some("symbol") {
            if let Some(nm) = c.as_list().and_then(|v| v.get(1)).and_then(|x| x.as_atom()) {
                next = parse_sub_unit(nm).unwrap_or(0);
            }
        }
        collect_lib_shapes(c, next, want, at, angle, mirror, out);
    }
}

/// Place a library-space pin (Y up) into schematic space (Y down) for a symbol
/// at `at` with rotation `angle` (0/90/180/270) and optional mirror.
///
/// KiCAD rotates the symbol first and mirrors it afterwards, in *sheet* space —
/// applying the mirror in library space first (the earlier implementation) put
/// 90°/270°+mirror pins on the wrong side (pots, transistors).
fn place_pin(lx: f64, ly: f64, at: (f64, f64), angle: f64, mirror: Option<char>) -> (f64, f64) {
    let a = (angle.round() as i64).rem_euclid(360);
    let (mut dx, mut dy) = match a {
        90 => (-ly, -lx),
        180 => (-lx, ly),
        270 => (ly, lx),
        _ => (lx, -ly),
    };
    match mirror {
        Some('x') => dy = -dy,
        Some('y') => dx = -dx,
        _ => {}
    }
    (at.0 + dx, at.1 + dy)
}

/// Extract a placed symbol.  KiCad 9/10 stores only pin UUIDs in the placed
/// instance; pin coordinates are defined by the matching entry in
/// `lib_symbols`.  `lib_defs` is therefore used as a geometry fallback when a
/// placed `(pin ...)` has no `(at ...)` child (the legacy KiCad 6/7 form).
fn extract_symbol<'a>(sym: &Sexpr, lib_defs: &HashMap<String, &'a Sexpr>) -> Option<KicadSymbol> {
    // In KiCAD 8 the placement geometry can live in `instances/project/symbol`.
    // `find_deep` takes the first such block, so the question is not "how many
    // sheet paths is this symbol on" but "how many *geometry* candidates are
    // there" — only then does taking the first discard something (03-B6).
    //
    // Measured over the 90 real KiCad 10 demo sheets: 341 placed symbols list
    // more than one `(project …)` under `instances`, and **not one** of them
    // carries its own `(symbol …)` block per path — there is a single shared
    // block, or none at all. So "N sheet paths" alone is not an ambiguity, and
    // warning on it would put 372 lines on `vme-wren` and its siblings while
    // nothing was lost.
    let (geom, competing_geometry) = if let Some(inst) = child(sym, "instances") {
        let mut candidates = Vec::new();
        collect(inst, "symbol", &mut candidates);
        (candidates.first().copied().unwrap_or(sym), candidates.len())
    } else {
        (sym, 0)
    };

    let lib_id = find_deep(sym, "lib_id")
        .and_then(|l| l.as_list())
        .and_then(|v| v.get(1))
        .and_then(|x| x.as_atom())
        .unwrap_or("")
        .to_string();

    let mut props = Vec::new();
    collect(sym, "property", &mut props);
    let mut reference = String::new();
    let mut value = String::new();
    let mut sense = String::new();
    let mut model_properties = HashMap::new();
    for p in &props {
        if let Some(key) = p.as_list().and_then(|v| v.get(1)).and_then(|x| x.as_atom())
            && let Some(property_value) =
                p.as_list().and_then(|v| v.get(2)).and_then(|x| x.as_atom())
        {
            model_properties.insert(key.to_ascii_uppercase(), property_value.to_string());
        }
        if let Some(v) = prop_value(p, "Reference") {
            reference = v;
        }
        if let Some(v) = prop_value(p, "Value") {
            value = v;
        }
        if let Some(v) = prop_value(p, "Sense") {
            sense = v;
        }
    }

    let at_node = child(geom, "at").or_else(|| child(sym, "at"));
    let at = at_node.and_then(list_at).unwrap_or((0.0, 0.0));
    let angle = at_node
        .and_then(|n| n.as_list())
        .and_then(|v| v.get(3))
        .and_then(|x| x.as_atom())
        .and_then(|x| x.parse::<f64>().ok())
        .unwrap_or(0.0);
    let mirror = mirror_of(geom).or_else(|| mirror_of(sym));

    // Unit number of this instance (multi-unit symbols like the dual TL072).
    let unit = child(sym, "unit")
        .and_then(|u| u.as_list())
        .and_then(|v| v.get(1))
        .and_then(|x| x.as_atom())
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(1);

    // Pins listed on the placed instance (numbers only in KiCad 9/10).
    let mut pin_nodes = Vec::new();
    collect(geom, "pin", &mut pin_nodes);
    // KiCAD 8+ marks a hidden pin on the instance itself; older files only hide
    // it in the library definition. Either way nothing can wire it.
    let mut instance_hidden: Vec<String> = Vec::new();
    for p in &pin_nodes {
        if p.as_list()
            .is_some_and(|v| v.iter().any(|c| c.as_atom() == Some("hide")))
        {
            if let Some(num) = p.as_list().and_then(|v| v.get(1)).and_then(|x| x.as_atom()) {
                instance_hidden.push(num.to_string());
            }
        }
    }

    // Library pins for the matching unit, used for geometry and names.
    let mut lib_pins: Vec<LibPin> = Vec::new();
    let mut shapes: Vec<Shape> = Vec::new();
    if let Some(lib) = lib_defs.get(&lib_id) {
        collect_lib_pins(lib, 0, unit, &mut lib_pins);
        collect_lib_shapes(lib, 0, unit, at, angle, mirror, &mut shapes);
    }

    let mut pins = Vec::new();
    let mut pin_names = Vec::new();
    let mut pin_nums = Vec::new();
    // Library pins already consumed by a placed pin. A symbol may legitimately
    // repeat a pin number (`duplicate_pin_numbers_are_jumpers`: solder jumpers,
    // `Device:NetTie`-style pads), and matching every occurrence to the *first*
    // library pin would collapse them onto one point and short the part.
    let mut claimed_lib_pins: Vec<usize> = Vec::new();
    let mut dropped_pins = 0usize;
    for p in &pin_nodes {
        let num = p
            .as_list()
            .and_then(|v| v.get(1))
            .and_then(|x| x.as_atom())
            .unwrap_or("");
        let libp = lib_pins
            .iter()
            .enumerate()
            .find(|(index, lp)| lp.num == num && !claimed_lib_pins.contains(index))
            .map(|(index, lp)| (index, lp));
        // KiCad 6/7 place explicit coordinates; 8+/9/10 resolve from the lib.
        // A placed pin whose library counterpart is missing is still placeable
        // when the instance carries coordinates — that is the normal case for a
        // symbol that `(extends ...)` another one, whose inherited pins live in
        // the parent definition. Dropping it would lose a real connection.
        let coord = match child(p, "at").and_then(list_at) {
            Some((x, y)) => Some((x, y)),
            None => libp.map(|(_, lp)| place_pin(lp.at.0, lp.at.1, at, angle, mirror)),
        };
        let Some((x, y)) = coord else {
            dropped_pins += 1;
            continue;
        };
        if let Some((index, _)) = libp {
            claimed_lib_pins.push(index);
        }
        let libp = libp.map(|(_, lp)| lp);
        // Pin stub line from the connection point toward the body.
        if let Some(lp) = libp {
            if lp.length > 0.0 {
                let ra = lp.angle.to_radians();
                let body = place_pin(
                    lp.at.0 + lp.length * ra.cos(),
                    lp.at.1 + lp.length * ra.sin(),
                    at,
                    angle,
                    mirror,
                );
                shapes.push(Shape::Poly {
                    pts: vec![[x, y], [body.0, body.1]],
                    fill: false,
                    width: 0.15,
                });
            }
        }
        pins.push(PinPt { x, y });
        pin_names.push(libp.map(|lp| lp.name.clone()).unwrap_or_default());
        pin_nums.push(num.to_string());
    }
    let hidden_pins: Vec<(String, String, String, bool)> = lib_pins
        .iter()
        .filter(|lp| lp.hidden || instance_hidden.iter().any(|n| *n == lp.num))
        .map(|lp| {
            (
                lp.num.clone(),
                lp.name.clone(),
                lp.etype.clone(),
                pin_nums.iter().any(|n| *n == lp.num),
            )
        })
        .collect();

    // A power symbol is whatever `lib_symbols` marks with `(power)`, in any
    // namespace: KiCAD's rescue feature rewrites `power:` to
    // `<project>-rescue:`, and the marker is what survives that.
    let marked_power = lib_defs
        .get(&lib_id)
        .is_some_and(|lib| child(lib, "power").is_some());
    let pn = power_net(&lib_id, &value, marked_power);
    let symbol_name = lib_id
        .rsplit(':')
        .next()
        .unwrap_or(&lib_id)
        .to_ascii_lowercase();
    let value_name = value.trim().to_ascii_lowercase();
    let is_ground_name = |name: &str| {
        matches!(
            name.trim_start_matches('/').to_ascii_uppercase().as_str(),
            "0" | "GND" | "AGND" | "DGND" | "GNDA" | "GNDD" | "VSS" | "EARTH" | "GROUND"
        )
    };
    let is_ground = is_ground_name(&symbol_name) || is_ground_name(&value_name);
    // Decision 03-D4: KiCAD expands `extends` when it writes a `.kicad_sch`
    // (measured: 0 occurrences of `extends` across the 116 library symbols of 20
    // real sheets, while 53.9 % of the 22 860 stdlib symbols use it), so the
    // normal path never sees one. A hand-edited or third-party file that keeps
    // the chain unresolved loses the inherited pins silently — record the parent
    // so the report can name it.
    let extends = lib_defs
        .get(&lib_id)
        .and_then(|lib| child(lib, "extends"))
        .and_then(|e| e.as_list())
        .and_then(|v| v.get(1))
        .and_then(|x| x.as_atom())
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    // `(alternate "…")` children of a pin name the functions that pin can serve.
    let mut alternate_functions: Vec<(String, String, Vec<String>)> = Vec::new();
    if let Some(lib) = lib_defs.get(&lib_id) {
        let mut lib_pin_nodes = Vec::new();
        collect(lib, "pin", &mut lib_pin_nodes);
        for lp in &lib_pin_nodes {
            let Some(items) = lp.as_list() else { continue };
            let alternates: Vec<String> = items
                .iter()
                .filter(|c| c.head() == Some("alternate"))
                .filter_map(|c| c.as_list()?.get(1)?.as_atom())
                .map(str::to_string)
                .collect();
            // One function is not a choice, it is the pin's only function; the
            // KiCAD libraries write those constantly and they are not news.
            if alternates.len() < 2 {
                continue;
            }
            let num = items
                .iter()
                .find(|c| c.head() == Some("number"))
                .and_then(|c| c.as_list()?.get(1)?.as_atom())
                .unwrap_or("")
                .to_string();
            let name = items
                .iter()
                .find(|c| c.head() == Some("name"))
                .and_then(|c| c.as_list()?.get(1)?.as_atom())
                .unwrap_or("")
                .to_string();
            alternate_functions.push((num, name, alternates));
        }
    }
    // Two spellings, and the one KiCAD writes is the property. Measured over the
    // 223 `*.kicad_sym` files of the KiCAD 10 standard library: 78 `Sim.Pins`
    // declarations, **all 78** written as `(property "Sim.Pins" "…")` inside the
    // library symbol and **0** as a direct `(Sim.Pins …)` child — including the
    // seven potentiometers (`1=r0 2=wiper 3=r1`) whose roles are exactly what
    // this is read for. Reading only the child form would have made the fix
    // dead code on every real file.
    let sim_pins = lib_defs.get(&lib_id).and_then(|lib| {
        child(lib, "Sim.Pins")
            .and_then(|n| n.as_list())
            .and_then(|v| v.get(1))
            .and_then(|x| x.as_atom())
            .map(str::to_string)
            .or_else(|| {
                let mut properties = Vec::new();
                collect(lib, "property", &mut properties);
                properties.iter().find_map(|p| prop_value(p, "Sim.Pins"))
            })
            .filter(|s| !s.trim().is_empty())
    });
    let flags = SymbolFlags::of(sym);
    Some(KicadSymbol {
        lib_id,
        reference,
        unit,
        value,
        at,
        angle,
        pins,
        pin_names,
        pin_nums,
        shapes,
        model_properties,
        hidden_pins,
        is_power: pn.is_some(),
        is_ground,
        net_override: pn.flatten(),
        extends,
        alternate_functions,
        sim_pins,
        competing_geometry,
        dropped_pins,
        flags,
        sense,
    })
}

/// `1 -> "A"`, `2 -> "B"`, … (KiCAD's multi-unit suffix).
///
/// Past 26 units the single letter runs out. `unit_letter` answered `'?'`, and
/// `?` is not a legal SPICE element name, so the whole component left the
/// namespace the reference belongs to (`R1?`, then `R1?_2` for the duplicate) —
/// the reference the user typed appeared nowhere in a report, and the id could
/// not be written to a deck. KiCAD itself continues the sequence as a second
/// letter (`AA`, `AB`, …) for exactly this case, so the importer does too: the
/// unit stays decodable, `U1AA` is unit 27 and `U1AB` is unit 28.
fn unit_suffix(unit: i64) -> String {
    let u = unit.max(1) as u32;
    if u <= 26 {
        return ((b'A' + (u - 1) as u8) as char).to_string();
    }
    // Past the single letters KiCAD switches to a pair: 27 → AA, 28 → AB, …,
    // 52 → AZ, 53 → BA. The pair is what makes the unit decodable, which a
    // single `?` was not.
    let index = u - 27;
    let first = b'A' + (index / 26) as u8;
    let second = b'A' + (index % 26) as u8;
    format!("{}{}", first as char, second as char)
}

/// KiCAD's `Sim.Pins` declaration, e.g. `"W=wiper 1=r0 3=r1"`.
///
/// The value maps a **pin name** to a role (`wiper`, `r0`, `r1`, `r2`, `cp`, …),
/// so it only says anything once the names are matched to the numbers the symbol
/// actually places — which is why it is parsed into indices, not kept as text.
struct SimRoles {
    /// The declaration verbatim, for the diagnostic that quotes it.
    raw: String,
    /// Indices of the pins declared as an end of the element (`r0`, `r1`, …).
    ends: Vec<usize>,
    /// Index of the pin declared `wiper`.
    wiper: Option<usize>,
    /// `(index, role name)` for every pin the declaration names, so the
    /// diagnostic can print what was honoured.
    all: Vec<(usize, String)>,
}

impl SimRoles {
    /// The A-W-B order the compiler wants, or `None` when the declaration does
    /// not name a wiper and two distinct ends.
    fn order(&self) -> Vec<usize> {
        let Some(w) = self.wiper else {
            return Vec::new();
        };
        let mut ends: Vec<usize> = self.ends.clone();
        ends.retain(|e| *e != w);
        ends.dedup();
        if ends.len() < 2 {
            return Vec::new();
        }
        vec![ends[0], w, ends[1]]
    }

    /// `"pin 1 = wiper, pins 2 and 3 = r0/r1"` — the mapping that was applied.
    fn describe(&self) -> String {
        self.all
            .iter()
            .map(|(index, role)| format!("pin {} = {role}", index + 1))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// Roles KiCAD knows that mean "one end of the element". Everything else
/// (`wiper`, `cp`, `sw`, …) is either the control or a model parameter.
fn sim_role_is_end(role: &str) -> bool {
    matches!(role, "r0" | "r1" | "r2" | "a" | "b" | "c" | "d" | "e" | "f")
}

/// Parse `"W=wiper 1=r0 3=r1"` against the symbol's pin names.
///
/// Returns `None` when the declaration is empty or names none of the symbol's
/// pins, which is the same as having no declaration: the caller falls back to
/// position and says so.
fn parse_sim_pins(raw: &str, names: &[String]) -> Option<SimRoles> {
    let mut ends = Vec::new();
    let mut wiper = None;
    let mut all = Vec::new();
    for token in raw.split_whitespace() {
        let Some((key, role)) = token.split_once('=') else {
            continue;
        };
        let role = role.trim().to_ascii_lowercase();
        // The key is a pin *name*; the compiler needs an index into `names`.
        // Some libraries write the 1-based pin number instead of the name.
        let index = names.iter().position(|n| n == key).or_else(|| {
            key.parse::<usize>()
                .ok()
                .filter(|n| *n >= 1 && *n <= names.len())
                .map(|n| n - 1)
        })?;
        if sim_role_is_end(&role) {
            ends.push(index);
        }
        if role == "wiper" {
            wiper = Some(index);
        }
        all.push((index, role));
    }
    if all.is_empty() {
        return None;
    }
    Some(SimRoles {
        raw: raw.to_string(),
        ends,
        wiper,
        all,
    })
}

/// Readable pin label: `"3:V+"` when the library pin has a name, else the number.
fn pin_label(num: &str, name: &str) -> String {
    let name = name.trim();
    if name.is_empty() || name == "~" || name == num {
        num.to_string()
    } else {
        format!("{num}:{name}")
    }
}

fn parse_kicad_value(s: &str) -> Option<f64> {
    let t = s.trim();
    let stripped = match t.chars().last() {
        Some(c) if matches!(c.to_ascii_uppercase(), 'V' | 'F' | 'H' | 'R' | 'Ω') => {
            &t[..t.len() - c.len_utf8()]
        }
        _ => t,
    };
    let core = if let Some(value) = stripped.strip_prefix("B->A") {
        value
    } else if stripped.starts_with(['A', 'B'])
        && stripped[1..]
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_digit() || matches!(c, '.' | '+' | '-'))
    {
        &stripped[1..]
    } else {
        stripped
    };
    parse_value(core).ok().filter(|value| value.is_finite())
}

fn mosfet_type_from_text(text: &str) -> Option<bool> {
    let t = text.trim().to_ascii_lowercase();
    if let Ok(value) = t.parse::<f64>()
        && value.is_finite()
    {
        return Some(value >= 0.0);
    }
    if matches!(
        t.as_str(),
        "p" | "pmos" | "p_mos" | "p-mos" | "pfet" | "p_fet" | "p-fet" | "p-channel" | "p channel"
    ) {
        return Some(false);
    }
    if matches!(
        t.as_str(),
        "n" | "nmos" | "n_mos" | "n-mos" | "nfet" | "n_fet" | "n-fet" | "n-channel" | "n channel"
    ) {
        return Some(true);
    }
    None
}

fn mosfet_polarity(lib_id: &str, value: &str, model_type: Option<&str>) -> Option<bool> {
    if let Some(nmos) = model_type.and_then(mosfet_type_from_text) {
        return Some(nmos);
    }
    let text = format!("{lib_id} {value}").to_ascii_lowercase();
    if [
        "pmos",
        "p_mos",
        "p-mos",
        "pfet",
        "p_fet",
        "p-fet",
        "p-channel",
        "p channel",
    ]
    .iter()
    .any(|marker| text.contains(marker))
    {
        return Some(false);
    }
    if [
        "nmos",
        "n_mos",
        "n-mos",
        "nfet",
        "n_fet",
        "n-fet",
        "n-channel",
        "n channel",
    ]
    .iter()
    .any(|marker| text.contains(marker))
    {
        return Some(true);
    }
    if ["2n700", "bss138", "ao3400", "fqp", "zvn", "dmg"]
        .iter()
        .any(|marker| text.contains(marker))
    {
        return Some(true);
    }
    if ["irf9", "fqa", "zvp", "dmp", "si7"]
        .iter()
        .any(|marker| text.contains(marker))
    {
        return Some(false);
    }
    if ["irf4", "irf5", "irf6", "irf7", "irf8"]
        .iter()
        .any(|marker| text.contains(marker))
    {
        return Some(true);
    }
    None
}

fn looks_like_mosfet(lib_id: &str, reference: &str, value: &str, model_type: Option<&str>) -> bool {
    let lower = lib_id.to_ascii_lowercase();
    let value_lower = value.to_ascii_lowercase();
    mosfet_polarity(lib_id, value, model_type).is_some()
        || lower.starts_with("device:m")
        || lower.contains("mosfet")
        || lower.contains("mos_fet")
        || lower.contains("mos-fet")
        || lower.contains("transistor_fet")
        || value_lower.contains("mosfet")
        || value_lower.contains("mos_fet")
        || value_lower.contains("mos-fet")
        || reference.to_ascii_uppercase().starts_with('M')
}

fn find_named_pin(names: &[String], labels: &[&str]) -> Result<Option<usize>, String> {
    let matches: Vec<usize> = names
        .iter()
        .enumerate()
        .filter(|(_, name)| labels.iter().any(|label| name.eq_ignore_ascii_case(label)))
        .map(|(index, _)| index)
        .collect();
    if matches.len() > 1 {
        return Err(format!("ambiguous {} terminal", labels.join("/")));
    }
    Ok(matches.into_iter().next())
}

type MosfetPinOrder = (Vec<usize>, Option<usize>, Vec<usize>);

fn mosfet_pin_order(names: &[String]) -> Result<MosfetPinOrder, String> {
    let drain =
        find_named_pin(names, &["D", "Drain"])?.ok_or_else(|| "missing D terminal".to_string())?;
    let gate =
        find_named_pin(names, &["G", "Gate"])?.ok_or_else(|| "missing G terminal".to_string())?;
    let source =
        find_named_pin(names, &["S", "Source"])?.ok_or_else(|| "missing S terminal".to_string())?;
    let bulk = find_named_pin(names, &["B", "Body", "Bulk", "Substrate"])?;

    let mut order = vec![drain, gate, source];
    if let Some(bulk) = bulk {
        order.push(bulk);
    }
    let extras: Vec<usize> = (0..names.len())
        .filter(|index| !order.contains(index))
        .collect();
    order.extend(extras.iter().copied());
    Ok((order, bulk, extras))
}

fn mosfet_model_params(
    symbol: &KicadSymbol,
    nmos: bool,
    import_diagnostics: &mut Vec<String>,
) -> HashMap<String, f64> {
    let mut params = HashMap::new();
    params.insert("TYPE".to_string(), if nmos { 1.0 } else { -1.0 });
    params.insert("VTH".to_string(), if nmos { 0.8 } else { -0.8 });
    params.insert("KP".to_string(), 3e-5);
    params.insert("LAMBDA".to_string(), 0.0);
    params.insert("GAMMA".to_string(), 0.0);
    params.insert("PHI".to_string(), 0.6);
    params.insert("W".to_string(), 1e-4);
    params.insert("L".to_string(), 1e-6);

    for (property, parameter) in [
        ("VTO", "VTH"),
        ("VTH", "VTH"),
        ("KP", "KP"),
        ("LAMBDA", "LAMBDA"),
        ("GAMMA", "GAMMA"),
        ("PHI", "PHI"),
        ("W", "W"),
        ("L", "L"),
        ("CGS", "CGS"),
        ("CGD", "CGD"),
        ("CGB", "CGB"),
        ("CBD", "CBD"),
        ("CBS", "CBS"),
        ("IS", "IS"),
        ("PB", "PB"),
        ("RD", "RD"),
        ("RS", "RS"),
    ] {
        let Some(raw) = symbol.model_properties.get(property) else {
            continue;
        };
        match parse_kicad_value(raw) {
            Some(value) => {
                params.insert(parameter.to_string(), value);
            }
            None => import_diagnostics.push(format!(
                "{} ({}): invalid MOSFET property {}='{}'; default retained",
                symbol.reference, symbol.lib_id, property, raw
            )),
        }
    }
    if let Some(raw) = symbol.model_properties.get("TYPE")
        && mosfet_type_from_text(raw).is_none()
    {
        import_diagnostics.push(format!(
            "{} ({}): invalid MOSFET TYPE property '{}'; channel type inferred from symbol/value",
            symbol.reference, symbol.lib_id, raw
        ));
    }
    params
}

/// Interpret a rail net name as a DC voltage, e.g. `+12V -> 12`, `-12V -> -12`,
/// `+3V3 -> 3.3`. Returns `None` for names like `VCC`.
fn rail_voltage(name: &str) -> Option<f64> {
    let t = name.trim().to_ascii_uppercase();
    let t = t.strip_suffix('V').unwrap_or(&t);
    let t = t.strip_prefix('+').unwrap_or(t);
    let t = t.replace('V', ".");
    t.parse::<f64>().ok()
}

/// Classify a placed symbol from its library id, reference and pin names.
/// Returns the model kind plus the *electrical pin order* (indices into the
/// symbol's pin list), so op-amps/LEDs map their pins correctly.
fn classify_pins(
    lib_id: &str,
    reference: &str,
    value: &str,
    model_type: Option<&str>,
    names: &[String],
) -> (ComponentKind, Vec<usize>, Option<String>) {
    let lower = lib_id.to_lowercase();
    let refup = reference.to_ascii_uppercase();
    let all_pins = || (0..names.len()).collect::<Vec<_>>();
    let unsupported = |reason: &str| {
        (
            ComponentKind::Connector,
            all_pins(),
            Some(format!(
                "{reference} ({lib_id}): {reason}; no electrical model applied"
            )),
        )
    };
    let find = |target: &str| {
        names
            .iter()
            .position(|name| name.eq_ignore_ascii_case(target))
    };

    if lower.contains("nettie") && names.len() == 2 {
        return (
            ComponentKind::Resistor,
            vec![0, 1],
            Some(format!(
                "{reference} ({lib_id}): net tie idealized as a 1 mΩ resistor"
            )),
        );
    }
    if lower.contains("nettie") {
        return unsupported("net tie has an incompatible pin count");
    }
    if lower.contains("ferritebead") {
        return unsupported("ferrite bead model is unsupported");
    }
    if lower.contains("instrumentation") {
        return unsupported("instrumentation amplifier model is unsupported");
    }
    if lower.contains("connector")
        || lower.contains("jack")
        || lower.contains("usb")
        || lower.contains("testpoint")
        || lower.contains("pinheader")
        || lower.contains("socket")
        || lower.contains("regulator")
        || lower.contains("converter")
        || refup.starts_with('J')
        || refup.starts_with("TP")
        || (refup.starts_with('P') && !refup.starts_with("POT"))
    {
        return unsupported("connector or mechanical part is not electrically modeled");
    }

    // К140УД12 / LM13600-class operational transconductance amplifier.
    // The SOIC-8 pinout is BAL1, −IN, +IN, V−, BAL2, OUT, V+, ISET; the symbol's
    // own pin names decide which pin is which.
    let is_ud1208 = lower.contains("уд1208")
        || lower.contains("ud1208")
        || lower.contains("140уд12")
        || lower.contains("ad623")
        || lower.contains("ad624")
        || lower.contains("lm13600")
        || lower.contains("lm13700");
    if is_ud1208 && names.len() >= 8 {
        let pick = |cands: &[&str]| cands.iter().find_map(|c| find(c));
        let pins = (
            pick(&["BAL1", "BALANCE1", "OS1", "OFFSET1"]),
            pick(&["-IN", "IN-", "INV", "-"]),
            pick(&["+IN", "IN+", "NONINV", "+"]),
            pick(&["V-", "VCC-", "VEE"]),
            pick(&["BAL2", "BALANCE2", "OS2", "OFFSET2"]),
            pick(&["OUT", "OUTPUT", "~"]),
            pick(&["V+", "VCC+", "VCC"]),
            pick(&["ISET", "I-SET", "FSET", "f_SET"]),
        );
        if let (Some(a), Some(b), Some(c), Some(d), Some(e), Some(f), Some(g), Some(h)) = pins {
            return (
                ComponentKind::Ud1208,
                vec![a, b, c, d, e, f, g, h],
                None,
            );
        }
        return unsupported("К140УД12 symbol pins could not be matched");
    }

    let looks_like_amp = lower.contains("operational")
        || lower.contains("amplifier")
        || lower.contains("opamp")
        || lower.contains("op_amp")
        || refup.starts_with('U');
    if names.len() == 3 && looks_like_amp {
        let output = find("~")
            .or_else(|| find("OUT"))
            .or_else(|| names.iter().position(String::is_empty));
        if let (Some(positive), Some(negative), Some(output)) = (find("+"), find("-"), output) {
            return (ComponentKind::OpAmp, vec![positive, negative, output], None);
        }
    }

    let looks_like_bjt = lower.contains("transistor_bjt")
        || lower.contains(":bc8")
        || lower.contains(":bc5")
        || lower.contains(":2n")
        || refup.starts_with('Q');
    if names.len() == 3
        && looks_like_bjt
        && let (Some(base), Some(collector), Some(emitter)) = (find("B"), find("C"), find("E"))
    {
        return (ComponentKind::Bjt, vec![collector, base, emitter], None);
    }

    if looks_like_mosfet(lib_id, reference, value, model_type) {
        if mosfet_polarity(lib_id, value, model_type).is_none() {
            return unsupported(
                "MOSFET channel type is not explicit in the library id, Value, or TYPE property",
            );
        }
        match mosfet_pin_order(names) {
            Ok((order, bulk, extras)) => {
                let mut notes = Vec::new();
                if bulk.is_none() {
                    notes.push(
                        "bulk/body pin is absent; Level 1 bulk is tied to source".to_string(),
                    );
                }
                if !extras.is_empty() {
                    let extra_names = extras
                        .iter()
                        .map(|index| {
                            let name = names[*index].trim();
                            if name.is_empty() {
                                "<unnamed>".to_string()
                            } else {
                                name.to_string()
                            }
                        })
                        .collect::<Vec<_>>()
                        .join(", ");
                    notes.push(format!(
                        "extra/unknown pin(s) [{extra_names}] retained but not used by the Level 1 model"
                    ));
                }
                let diagnostic = (!notes.is_empty())
                    .then(|| format!("{reference} ({lib_id}): {}", notes.join("; ")));
                return (ComponentKind::Mosfet, order, diagnostic);
            }
            Err(reason) => {
                return unsupported(&format!("MOSFET pin mapping is unsupported: {reason}"));
            }
        }
    }

    // `(anode, cathode)`. Pin *names* are the only reliable source; a symbol
    // without them falls back to the KiCad library convention (pin 1 = K,
    // pin 2 = A, as in `Device:LED` and `Diode:BAV99`) and says so, because a
    // reversed diode is otherwise indistinguishable from a working one.
    let mut diode_note: Option<String> = None;
    let diode = match (find("A"), find("K")) {
        (Some(anode), Some(cathode)) => Some(vec![anode, cathode]),
        _ if lower.starts_with("device:d") && names.len() == 2 => {
            diode_note = Some(format!(
                "{reference} ({lib_id}): the symbol has no A/K pin names, so the diode is oriented from the KiCad pin convention (1 = K, 2 = A)"
            ));
            Some(vec![1, 0])
        }
        _ => None,
    };
    if lower.contains("led") && names.len() == 2 {
        return (
            ComponentKind::Led,
            diode.unwrap_or_else(|| vec![1, 0]),
            diode_note,
        );
    }
    if (lower.starts_with("device:d") || lower.contains("diode") || lower.contains("bav"))
        && names.len() == 2
        && let Some(order) = diode
    {
        return (ComponentKind::Diode, order, diode_note);
    }

    if (lower.contains("potentiometer") || refup.starts_with("RV") || refup.starts_with("POT"))
        && names.len() == 3
    {
        return (ComponentKind::Potentiometer, vec![0, 1, 2], None);
    }
    if (lower.contains("switch") || lower.contains("jumper") || refup.starts_with("SW"))
        && names.len() == 2
    {
        return (ComponentKind::Switch, vec![0, 1], None);
    }
    if lower.starts_with("device:r") && names.len() == 2 {
        return (ComponentKind::Resistor, vec![0, 1], None);
    }
    if lower.starts_with("device:c") && names.len() == 2 {
        return (ComponentKind::Capacitor, vec![0, 1], None);
    }
    if lower.starts_with("device:l") && names.len() == 2 {
        return (ComponentKind::Inductor, vec![0, 1], None);
    }
    if lower.starts_with("device:f") && names.len() == 2 {
        return (ComponentKind::Cccs, vec![0, 1], None);
    }
    if lower.starts_with("device:h") && names.len() == 2 {
        return (ComponentKind::Ccvs, vec![0, 1], None);
    }
    if lower.starts_with("device:v") && names.len() == 2 {
        return (ComponentKind::VoltageSource, vec![0, 1], None);
    }
    if lower.starts_with("device:i") && names.len() == 2 {
        return (ComponentKind::CurrentSource, vec![0, 1], None);
    }

    // Nothing in the library id identifies the part, so the reference letter is
    // the only evidence left. That is a guess (a varistor annotated `R5` looks
    // exactly like a resistor here), so it is reported rather than assumed.
    if names.len() == 2 {
        let kind = match refup.chars().next() {
            Some('R') => ComponentKind::Resistor,
            Some('C') => ComponentKind::Capacitor,
            Some('L') => ComponentKind::Inductor,
            Some('D') => ComponentKind::Diode,
            _ => ComponentKind::Connector,
        };
        if kind != ComponentKind::Connector {
            return (
                kind,
                vec![0, 1],
                Some(format!(
                    "{reference} ({lib_id}): the library id does not name a known part, so the model was chosen from the reference prefix '{refup}' alone"
                )),
            );
        }
    }
    unsupported("unsupported symbol or incompatible pin topology")
}

/// What a file says it *is*, read from its first bytes instead of its name.
///
/// A KiCad schematic under the wrong name — `design.kicad_sch.bak`, `.orig`, a
/// `~` copy, or no extension at all — used to be handed to the SPICE parser,
/// which answered with a syntax complaint about a file that is not SPICE
/// (03-A9). Those names are the most common junk in a working directory, and
/// the answer named neither the format nor the way out. This looks at the root
/// atom instead, so the caller can say what the file actually holds.
///
/// A UTF-8 BOM is skipped first, exactly as [`parse_sexprs`] does: an editor
/// that writes one must not change what the file is taken for (audit K-10).
pub fn kicad_root(text: &str) -> Option<&'static str> {
    let head = text.strip_prefix('\u{feff}').unwrap_or(text).trim_start();
    let name: String = head
        .strip_prefix('(')?
        .chars()
        .take_while(|c| !c.is_whitespace() && *c != '(' && *c != ')')
        .collect();
    match name.as_str() {
        "kicad_sch" => Some("kicad_sch"),
        "kicad_pcb" => Some("kicad_pcb"),
        _ => None,
    }
}

/// The Eeschema ≤ 5 text format (`EESchema Schematic File Version 4`), which is
/// not an s-expression at all.
///
/// `.sch` is an accepted input name, so a legacy sheet is deliberately sent to
/// the KiCAD importer — where it used to fail with `expected one kicad_sch
/// root`, a message about the wrong document rather than about the one in hand
/// (03-A10).
pub fn is_legacy_eeschema(text: &str) -> bool {
    text.strip_prefix('\u{feff}')
        .unwrap_or(text)
        .trim_start()
        .starts_with("EESchema Schematic File Version")
}

/// What a caller has to be told about a legacy sheet, naming the way out.
pub const LEGACY_KICAD_MESSAGE: &str = "this is a legacy KiCAD schematic (Eeschema v4 text \
format, KiCAD 5 or older), not an s-expression file — convert it first: \
`kicad-cli sch upgrade <file>.sch -o <file>.kicad_sch`, or open it in Eeschema and \
use File -> Save As";

pub fn parse_kicad_sch(text: &str) -> Result<Project, String> {
    // Checked before the s-expression parser, which would answer about the
    // syntax of a format this one is not written in (03-A10).
    if is_legacy_eeschema(text) {
        return Err(LEGACY_KICAD_MESSAGE.into());
    }
    let top = parse_sexprs(text).map_err(|e| format!("kicad parse: {}", e))?;
    let [root] = top.as_slice() else {
        return Err("expected one kicad_sch root".into());
    };
    if root.head() != Some("kicad_sch") {
        return Err("expected kicad_sch root".into());
    }

    let mut import_diagnostics = Vec::new();
    let mut sheets = Vec::new();
    collect(root, "sheet", &mut sheets);
    // Every property, not just the first one. `child(node, "property")` returns
    // the head match only, and KiCAD writes `Sheetname` *before* `Sheetfile`
    // (`…/kicad/demos/complex_hierarchy/complex_hierarchy.kicad_sch:3639`,
    // `…/kicad/demos/cm5_minima/CM5_MINIMA_3.kicad_sch:7222`), so the old read
    // asked `Sheetfile` of the `Sheetname` property, got nothing, and stayed
    // silent about every hierarchical design it had only half read.
    let child_sheets: std::collections::BTreeSet<String> = sheets
        .iter()
        .filter_map(|sheet| {
            let mut properties = Vec::new();
            collect(sheet, "property", &mut properties);
            properties
                .iter()
                .find_map(|property| prop_value(property, "Sheetfile"))
        })
        .filter(|path| !path.is_empty())
        .collect();
    for path in &child_sheets {
        import_diagnostics.push(format!(
            "unsupported hierarchy: child sheet '{path}' was not loaded by the text-only importer"
        ));
    }
    for (section, label) in [
        ("bus", "bus segment"),
        ("bus_entry", "bus entry"),
        ("bus_alias", "bus alias"),
        ("hierarchical_label", "hierarchical label"),
    ] {
        let mut nodes = Vec::new();
        collect(root, section, &mut nodes);
        if !nodes.is_empty() {
            import_diagnostics.push(format!(
                "unsupported connectivity: {} {label} node(s) were not imported",
                nodes.len()
            ));
        }
    }

    // Map library symbol IDs to their definitions for KiCad 8+ pin geometry.
    let mut lib_defs: HashMap<String, &Sexpr> = HashMap::new();
    if let Some(lib) = child(root, "lib_symbols") {
        if let Some(items) = lib.as_list() {
            for item in items {
                if item.head() == Some("symbol") {
                    if let Some(id) = item
                        .as_list()
                        .and_then(|v| v.get(1))
                        .and_then(|x| x.as_atom())
                    {
                        lib_defs.insert(id.to_string(), item);
                    }
                }
            }
        }
    }

    let mut symbols = Vec::new();
    collect_placed_symbols(root, &mut symbols);

    let mut ksyms = Vec::new();
    for s in &symbols {
        if let Some(ks) = extract_symbol(s, &lib_defs) {
            if ks
                .reference
                .chars()
                .any(|character| character.is_whitespace() || matches!(character, '(' | ')'))
            {
                return Err(format!("invalid component reference '{}'", ks.reference));
            }
            for (num, name, etype, placed) in &ks.hidden_pins {
                let shown = if name.is_empty() { "<unnamed>" } else { name };
                if *placed {
                    // The geometry *was* recovered from `lib_symbols`, so the pin
                    // is wired like any other — but a human cannot confirm that
                    // on the sheet, so the connection is reported as unverifiable.
                    import_diagnostics.push(format!(
                        "hidden {etype} pin {num} ({shown}) on {} ({}) is invisible on the sheet; it was wired from the library geometry, verify the connection by hand",
                        ks.reference, ks.lib_id
                    ));
                } else {
                    import_diagnostics.push(format!(
                        "hidden {etype} pin {num} ({shown}) on {} ({}) could not be placed; a net that exists only through it disappears",
                        ks.reference, ks.lib_id
                    ));
                }
            }
            if (ks.angle.rem_euclid(90.0)).abs() > 1e-6 {
                import_diagnostics.push(format!(
                    "symbol {} ({}) is rotated by {} deg, which is not a multiple of 90; the symbol is placed as if it were 0 deg",
                    ks.reference, ks.lib_id, ks.angle
                ));
            }
            // 03-D4: the library definition is `(extends "…")`, so the inherited
            // pins live in the parent. KiCAD expands this on save and never
            // writes it, but a hand-edited file does — and if the placed
            // instance carries UUIDs only (the KiCAD 8 form) there is nothing
            // left to place the inherited pin from. Naming the parent is the
            // difference between "1 pin of 2, check the sheet" and silence.
            if let Some(parent) = &ks.extends
                && ks.dropped_pins > 0
            {
                import_diagnostics.push(format!(
                    "symbol {} ({}) extends {}: {} of its pins are declared in the parent, not in its own definition, and could not be placed; check that unit on the sheet by hand",
                    ks.reference, ks.lib_id, parent, ks.dropped_pins
                ));
            }
            // 03-B6: more than one geometry block under `instances` means the
            // importer used one and dropped the rest. Several `(project …)`
            // entries with a single shared geometry block — what KiCAD writes —
            // is not this case and stays silent.
            if ks.competing_geometry > 1 {
                import_diagnostics.push(format!(
                    "symbol {} ({}) carries {} placement blocks under `instances`; the first one was used and the others were discarded",
                    ks.reference, ks.lib_id, ks.competing_geometry
                ));
            }
            // 03-B5: one physical pin, several logical functions. Only the
            // primary name is modelled, so the alternatives have to be on record
            // — a reader comparing against KiCAD's netlist otherwise has no way
            // to know a function was dropped.
            for (num, name, alternates) in &ks.alternate_functions {
                let shown = if name.is_empty() { "" } else { name };
                import_diagnostics.push(format!(
                    "pin {num}{} of {} ({}) declares {} alternate functions ({}); only the primary name is modelled",
                    if shown.is_empty() {
                        String::new()
                    } else {
                        format!(" ({shown})")
                    },
                    ks.reference,
                    ks.lib_id,
                    alternates.len(),
                    alternates.join(", ")
                ));
            }
            // 03-A13 / decision 03-D3, variant A: none of these flags changes
            // what is simulated — every part keeps taking part, because variant
            // B would silently diverge from KiCAD's netlist (which omits `dnp`
            // parts) and variant C would change `Project`'s semantics for zone
            // 02. What the flags do change is what a *reader* should expect, so
            // each one that was set is recorded by name.
            if ks.flags.dnp {
                import_diagnostics.push(format!(
                    "DNP: {} ({}) is not populated; it is still simulated",
                    ks.reference, ks.lib_id
                ));
            }
            if ks.flags.exclude_from_sim {
                import_diagnostics.push(format!(
                    "excluded from simulation: {} ({}) is marked `exclude_from_sim`; it is still simulated here",
                    ks.reference, ks.lib_id
                ));
            }
            if !ks.flags.on_board {
                import_diagnostics.push(format!(
                    "not on the board: {} ({}) is marked `on_board no`, so no footprint is expected for it",
                    ks.reference, ks.lib_id
                ));
            }
            if !ks.flags.in_bom {
                import_diagnostics.push(format!(
                    "not in the BOM: {} ({}) is marked `in_bom no`",
                    ks.reference, ks.lib_id
                ));
            }
            if ks.pins.is_empty() {
                if ks.is_power {
                    return Err(format!(
                        "power symbol {} ({}) has no electrical pins",
                        ks.reference, ks.lib_id
                    ));
                }
                if ks.reference.starts_with('#') {
                    continue;
                }
                import_diagnostics.push(format!(
                    "unresolved symbol {} ({}): electrical pin geometry is unavailable; retained as Connector",
                    ks.reference, ks.lib_id
                ));
            }
            ksyms.push(ks);
        }
    }
    // A sheet with no symbols is a valid KiCAD project, not a broken one: an
    // enclosure drawing, a mechanical sheet, a blank template. Four of the 19
    // projects KiCAD itself ships are exactly that (`EuroCard160mmX100mm`,
    // `Hammond_1593K_Enclosure`, `mr_diagrams_small_parts`,
    // `mr_diagrams_large_parts`) and used to fail the import outright. Decision
    // 03-D1, variant C: import succeeds, the emptiness is stated, and the
    // project is marked partial so a comparison over it cannot read as a pass.
    let partial = ksyms.is_empty();
    if partial {
        import_diagnostics.push(
            "this sheet has no symbols; nothing to import — a schematic with no \
             symbols has nothing to compare against a board"
                .to_string(),
        );
    }

    // Gather connectivity geometry: wire endpoints, junctions, labels.
    let mut wires = Vec::new();
    collect(root, "wire", &mut wires);
    let mut wire_pts: Vec<(f64, f64)> = Vec::new();
    let mut wire_segments: Vec<((f64, f64), (f64, f64))> = Vec::new();
    for w in &wires {
        if let Some(pts) = child(w, "pts") {
            if let Some(list) = pts.as_list() {
                let mut seg: Vec<(f64, f64)> = Vec::new();
                for c in list {
                    if c.head() == Some("xy") {
                        if let Some(p) = list_at(c) {
                            wire_pts.push(p);
                            seg.push(p);
                        }
                    }
                }
                for k in 0..seg.len().saturating_sub(1) {
                    wire_segments.push((seg[k], seg[k + 1]));
                }
            }
        }
    }

    let mut junctions = Vec::new();
    collect(root, "junction", &mut junctions);
    let jpts: Vec<(f64, f64)> = junctions
        .iter()
        .filter_map(|j| child(j, "at").and_then(list_at))
        .collect();

    // labels / global labels assign explicit net names and are drawn on the sheet
    let mut net_labels: Vec<NetLabel> = Vec::new();
    for (head, global) in [("label", false), ("global_label", true)] {
        let mut ls = Vec::new();
        collect(root, head, &mut ls);
        for l in ls {
            let at_node = child(l, "at");
            let at = at_node.and_then(list_at);
            let angle = at_node
                .and_then(|n| n.as_list())
                .and_then(|v| v.get(3))
                .and_then(|x| x.as_atom())
                .and_then(|s| s.parse::<f64>().ok())
                .unwrap_or(0.0);
            let txt = l.as_list().and_then(|v| v.get(1)).and_then(|x| x.as_atom());
            if let (Some((x, y)), Some(txt)) = (at, txt) {
                net_labels.push(NetLabel {
                    text: txt.to_string(),
                    x,
                    y,
                    angle,
                    global,
                });
            }
        }
    }
    let label_pts: Vec<((f64, f64), String)> = net_labels
        .iter()
        .map(|l| ((l.x, l.y), l.text.clone()))
        .collect();

    // deliberate no-connect markers (rendered as small X, excluded from nets)
    let mut no_connect_nodes = Vec::new();
    collect(root, "no_connect", &mut no_connect_nodes);
    let no_connects: Vec<[f64; 2]> = no_connect_nodes
        .iter()
        .filter_map(|n| child(n, "at").and_then(list_at))
        .map(|(x, y)| [x, y])
        .collect();

    // Register every geometric point; coincident points collapse to one index.
    let mut reg = PointRegistry::default();
    for ks in &ksyms {
        for p in &ks.pins {
            reg.add(p.x, p.y);
        }
    }
    for p in &wire_pts {
        reg.add(p.0, p.1);
    }
    for p in &jpts {
        reg.add(p.0, p.1);
    }
    for (p, _) in &label_pts {
        reg.add(p.0, p.1);
    }

    // A wire segment connects its own endpoints.
    for (a, b) in &wire_segments {
        reg.union_xy(*a, *b);
    }

    for p in &wire_pts {
        for (a, b) in &wire_segments {
            if point_on_segment(*p, *a, *b) {
                reg.union_xy(*p, *a);
            }
        }
    }

    let mut mid_pts: Vec<(f64, f64)> = label_pts.iter().map(|(p, _)| *p).collect();
    mid_pts.extend(jpts.iter().copied());
    for p in &mid_pts {
        for (a, b) in &wire_segments {
            if point_on_segment(*p, *a, *b) {
                reg.union_xy(*p, *a);
            }
        }
    }

    // Pick the reference ground: the most used ground symbol variant becomes
    // SPICE node `0`; other variants keep their own net name (joined to `0`
    // only where the schematic joins them, e.g. via a net tie).
    for ks in &mut ksyms {
        if ks.is_ground
            && ks.is_power
            && ks.net_override.is_none()
            && !ks.value.trim().eq_ignore_ascii_case("PWR_FLAG")
        {
            ks.net_override = Some("0".to_string());
        }
    }
    let mut ground_rank: HashMap<String, (usize, u8)> = HashMap::new();
    for ks in &ksyms {
        if ks.is_ground {
            if let Some(name) = &ks.net_override {
                let prio = if name.eq_ignore_ascii_case("GND") {
                    0
                } else if name.eq_ignore_ascii_case("GNDD") {
                    1
                } else {
                    2
                };
                let e = ground_rank.entry(name.clone()).or_insert((0, prio));
                e.0 += 1;
            }
        }
    }
    let primary_ground = ground_rank
        .iter()
        .max_by(|a, b| a.1.0.cmp(&b.1.0).then(a.1.1.cmp(&b.1.1)).then(b.0.cmp(a.0)))
        .map(|(name, _)| name.clone());
    if let Some(primary) = &primary_ground {
        for ks in &mut ksyms {
            if ks.is_ground && ks.net_override.as_deref() == Some(primary.as_str()) {
                ks.net_override = Some("0".to_string());
            }
        }
    }

    let mut labels_by_root: HashMap<usize, Vec<String>> = HashMap::new();
    for (point, text) in &label_pts {
        let index = reg.add(point.0, point.1);
        let root = reg.root(index);
        let names = labels_by_root.entry(root).or_default();
        if !names.contains(text) {
            names.push(text.clone());
        }
    }
    let mut power_by_root: HashMap<usize, Vec<String>> = HashMap::new();
    for ks in &ksyms {
        let Some(name) = &ks.net_override else {
            continue;
        };
        for point in &ks.pins {
            let index = reg.add(point.x, point.y);
            let root = reg.root(index);
            let names = power_by_root.entry(root).or_default();
            if !names.contains(name) {
                names.push(name.clone());
            }
        }
    }
    let mut named_roots: std::collections::BTreeSet<usize> =
        labels_by_root.keys().copied().collect();
    named_roots.extend(power_by_root.keys().copied());
    let mut net_name = HashMap::new();
    for root in named_roots {
        let labels = labels_by_root.get(&root).cloned().unwrap_or_default();
        let powers = power_by_root.get(&root).cloned().unwrap_or_default();
        let mut all_names = labels.clone();
        for name in &powers {
            if !all_names.contains(name) {
                all_names.push(name.clone());
            }
        }
        if all_names.len() > 1 {
            import_diagnostics.push(format!(
                "net-name conflict on one connected root: {}; using explicit label semantics",
                all_names.join(", ")
            ));
        }
        let selected = labels
            .iter()
            .find(|label| {
                primary_ground
                    .as_deref()
                    .is_some_and(|ground| label.eq_ignore_ascii_case(ground))
            })
            .map(|_| "0".to_string())
            .or_else(|| labels.first().cloned())
            .or_else(|| powers.iter().find(|power| power.as_str() == "0").cloned())
            .or_else(|| powers.first().cloned());
        if let Some(name) = selected {
            net_name.insert(root, name);
        }
    }
    let mut net_counter = 0usize;
    // Net names this importer made up, as opposed to ones the sheet declared
    // (a label or a power symbol). Only these are ours to rename later.
    let mut invented_nets: Vec<String> = Vec::new();
    // Which `no_connect` markers actually landed on a pin. The old code counted
    // markers, not matches: a marker sitting on a wire (KiCAD itself rejects
    // that, but a hand-edited file carries plenty) reported "1 deliberate
    // no_connect marker(s) retained as open pins" while no pin had been opened
    // — the importer claimed a change that had not happened. 03-A11.
    let mut matched_markers: std::collections::BTreeSet<usize> = Default::default();

    // Multi-unit parts (e.g. a dual op-amp) share one reference; KiCAD
    // distinguishes them with a unit letter (U1A / U1B), which also keeps SPICE
    // element names unique.
    let mut ref_count: std::collections::HashMap<&str, usize> = Default::default();
    for ks in &ksyms {
        if !ks.reference.starts_with('#') {
            *ref_count.entry(ks.reference.as_str()).or_default() += 1;
        }
    }

    // Build project components.
    let mut components: Vec<ProjectComponent> = Vec::new();
    let mut hidden_pin_nets: Vec<(String, String, String, String, String)> = Vec::new();
    let mut taken_ids: std::collections::HashSet<String> = Default::default();
    for ks in &ksyms {
        // Ground power symbols become a `Ground` marker; rails become inert
        // `Power` markers that still draw their symbol and pin (so the parts
        // wired to them no longer look disconnected); flags are ignored.
        let is_ground = ks.is_power && ks.is_ground;
        let is_primary_ground = is_ground && ks.net_override.as_deref() == Some("0");
        let is_nettie = ks.lib_id.to_ascii_lowercase().contains("nettie");
        let (mut kind, mut order, model_diagnostic) = if is_primary_ground {
            (ComponentKind::Ground, vec![0usize], None)
        } else if ks.is_power {
            (ComponentKind::Power, vec![0usize], None)
        } else {
            classify_pins(
                &ks.lib_id,
                &ks.reference,
                &ks.value,
                ks.model_properties.get("TYPE").map(String::as_str),
                &ks.pin_names,
            )
        };
        // 03-B3: when the library declares `Sim.Pins`, the *file* says which pin
        // is the wiper and which are the two ends. Falling back to position
        // (pin 2 is the wiper, by convention) wires a symbol that numbers its
        // pins `W`, `X`, `Z` backwards — a divider running the wrong way with no
        // diagnostic. The declaration wins; the fallback is announced either way,
        // because "taken from position" is an assumption about someone's design.
        if kind == ComponentKind::Potentiometer {
            let roles = ks
                .sim_pins
                .as_deref()
                .and_then(|s| parse_sim_pins(s, &ks.pin_names))
                .and_then(|r| {
                    // Keep only a declaration that actually resolves to a wiper
                    // and two distinct ends; anything else is a fallback, not a
                    // mapping.
                    (!r.order().is_empty()).then_some(r)
                });
            match roles {
                Some(roles) => {
                    order = roles.order();
                    import_diagnostics.push(format!(
                        "model-assumption: {} ({}): pin roles taken from the symbol's own Sim.Pins '{}' ({}), not from position",
                        ks.reference, ks.lib_id, roles.raw, roles.describe()
                    ));
                }
                None => {
                    let why = match ks.sim_pins.as_deref() {
                        Some(raw) => format!(
                            "Sim.Pins '{raw}' names no wiper and two ends this importer can map"
                        ),
                        None => "the symbol declares no Sim.Pins".to_string(),
                    };
                    import_diagnostics.push(format!(
                        "model-assumption: {} ({}): {why}, so the pin roles are taken from position — pin 2 is taken to be the wiper",
                        ks.reference, ks.lib_id
                    ));
                }
            }
        }
        let mut value = 0.0;
        if !ks.is_power
            && matches!(
                kind,
                ComponentKind::Resistor
                    | ComponentKind::Capacitor
                    | ComponentKind::Inductor
                    | ComponentKind::VoltageSource
                    | ComponentKind::CurrentSource
                    | ComponentKind::Cccs
                    | ComponentKind::Ccvs
                    | ComponentKind::Potentiometer
            )
        {
            if is_nettie {
                value = 1e-3;
            } else if kind == ComponentKind::Potentiometer {
                match parse_kicad_value(&ks.value) {
                    Some(parsed) => value = parsed,
                    None => {
                        value = 1e-3;
                        import_diagnostics.push(format!(
                            "model-assumption: {} ({}): non-numeric value '{}' retains the 1 mΩ potentiometer fallback",
                            ks.reference, ks.lib_id, ks.value
                        ));
                    }
                }
            } else {
                match parse_kicad_value(&ks.value) {
                    Some(parsed) => value = parsed,
                    None => {
                        kind = ComponentKind::Connector;
                        order = (0..ks.pins.len()).collect();
                        import_diagnostics.push(format!(
                            "model-substitution: {} ({}): non-numeric value '{}' is unsupported; retained as Connector",
                            ks.reference, ks.lib_id, ks.value
                        ));
                    }
                }
            }
        }
        if let Some(diagnostic) = model_diagnostic {
            let category = if kind == ComponentKind::Mosfet {
                "model-assumption"
            } else {
                "model-substitution"
            };
            import_diagnostics.push(format!("{category}: {diagnostic}"));
        }
        if matches!(kind, ComponentKind::Resistor | ComponentKind::Potentiometer) && value <= 0.0 {
            value = 1e-3;
            import_diagnostics.push(format!(
                "model-substitution: {} ({}): non-positive resistance is idealized as 1 mΩ",
                ks.reference, ks.lib_id
            ));
        }
        if kind == ComponentKind::Mosfet && order.len() < 4 {
            let source = order[2];
            order.insert(3, source);
        }
        for i in 0..ks.pins.len() {
            if !order.contains(&i) {
                order.push(i);
            }
        }

        let mut nets: Vec<String> = Vec::new();
        let mut pin_pts: Vec<[f64; 2]> = Vec::new();
        let mut pin_labels: Vec<String> = Vec::new();
        for &i in &order {
            let p = &ks.pins[i];
            let idx = reg.add(p.x, p.y);
            let r = reg.root(idx);
            let name = match net_name.get(&r) {
                Some(n) => n.clone(),
                None => {
                    let n = format!("N{}", net_counter);
                    net_counter += 1;
                    net_name.insert(r, n.clone());
                    invented_nets.push(n.clone());
                    n
                }
            };
            let nc = no_connects
                .iter()
                .enumerate()
                .find(|(_, q)| (q[0] - p.x).abs() < 0.02 && (q[1] - p.y).abs() < 0.02)
                .map(|(index, _)| index);
            if let Some(index) = nc {
                matched_markers.insert(index);
            }
            nets.push(if nc.is_some() { String::new() } else { name });
            pin_pts.push([p.x, p.y]);
            pin_labels.push(pin_label(
                ks.pin_nums.get(i).map(String::as_str).unwrap_or(""),
                ks.pin_names.get(i).map(String::as_str).unwrap_or(""),
            ));
        }
        // Hidden pins that landed on a net are re-checked for "is this supply
        // pin the only thing on its net?" once every component is known.
        for (num, name, _, placed) in &ks.hidden_pins {
            if !placed {
                continue;
            }
            if let Some(slot) = ks
                .pin_nums
                .iter()
                .position(|n| n == num)
                .and_then(|index| nets.get(index))
            {
                hidden_pin_nets.push((
                    ks.reference.clone(),
                    ks.lib_id.clone(),
                    num.clone(),
                    name.clone(),
                    slot.clone(),
                ));
            }
        }

        let mut params = std::collections::HashMap::new();
        match kind {
            ComponentKind::Mosfet => {
                params = mosfet_model_params(
                    ks,
                    mosfet_polarity(
                        &ks.lib_id,
                        &ks.value,
                        ks.model_properties.get("TYPE").map(String::as_str),
                    )
                    .unwrap_or(true),
                    &mut import_diagnostics,
                );
            }
            ComponentKind::Diode => {
                params.insert("IS".to_string(), 1e-12);
                params.insert("VT".to_string(), 0.02585);
            }
            // A TL072 gets its real bandwidth. Without a GBW the stage is a bare
            // VCVS with no roll-off, and a filter loop built from it cannot be
            // judged (see `crate::devices`).
            ComponentKind::OpAmp => {
                let up = format!("{}{}", ks.lib_id.to_uppercase(), ks.value.to_uppercase());
                if ["TL072", "TL074", "TL071", "TL075"]
                    .iter()
                    .any(|t| up.contains(t))
                {
                    params.insert("A".to_string(), 2.0e5);
                    params.insert("GBW".to_string(), 3.0e6);
                    params.insert("CP".to_string(), 10e-12);
                    params.insert("VSAT".to_string(), 10.0);
                    params.insert("II".to_string(), 60e-9);
                }
            }
            // К140УД12: the datasheet's own numbers (15 µA class, A_U = 50 000,
            // f1 = 0.1 MHz, I_i = 5 nA, output limit ≈ 10 V on ±12 V).
            ComponentKind::Ud1208 => {
                params.insert("ISET".to_string(), 15e-6);
                params.insert("AU".to_string(), 5.0e4);
                params.insert("F1".to_string(), 1.0e5);
                params.insert("II".to_string(), 5e-9);
                params.insert("RIN".to_string(), 1.0e12);
                params.insert("VSAT".to_string(), 10.0);
            }
            // Generic small-signal defaults; a PNP is recognised from its symbol
            // name (BC857, BC807, 2N3906, ... do not say "PNP").
            ComponentKind::Bjt => {
                let up = format!("{}{}", ks.lib_id.to_uppercase(), ks.value.to_uppercase());
                let pnp = up.contains("PNP")
                    || [
                        "BC857", "BC807", "BC559", "BC560", "2N3906", "A1015", "3906",
                    ]
                    .iter()
                    .any(|t| up.contains(t));
                params.insert("NPN".to_string(), if pnp { 0.0 } else { 1.0 });
                params.insert("IS".to_string(), 1e-14);
                params.insert("BF".to_string(), if pnp { 150.0 } else { 200.0 });
                params.insert("BR".to_string(), 2.0);
                // A vendor field on the symbol wins over the generic default,
                // the same way the MOSFET branch reads its properties.
                for (property, parameter) in [
                    ("IS", "IS"),
                    ("BF", "BF"),
                    ("BR", "BR"),
                    ("VAF", "VAF"),
                    ("CJE", "CJE"),
                    ("CJC", "CJC"),
                    ("RB", "RB"),
                    ("RC", "RC"),
                    ("RE", "RE"),
                    ("TF", "TF"),
                    ("TR", "TR"),
                    ("ISE", "ISE"),
                    ("ISC", "ISC"),
                    ("IKF", "IKF"),
                    ("IKR", "IKR"),
                    ("NF", "NF"),
                    ("NR", "NR"),
                    ("NE", "NE"),
                    ("NC", "NC"),
                ] {
                    let Some(raw) = ks.model_properties.get(property) else {
                        continue;
                    };
                    match parse_kicad_value(raw) {
                        Some(value) => {
                            params.insert(parameter.to_string(), value);
                        }
                        None => import_diagnostics.push(format!(
                            "{} ({}): invalid BJT property {}='{}'; default retained",
                            ks.reference, ks.lib_id, property, raw
                        )),
                    }
                }
            }
            // LED: ~1.9 V forward drop (ideality ≈ 2).
            ComponentKind::Led => {
                params.insert("IS".to_string(), 1e-18);
                params.insert("VT".to_string(), 0.0517);
            }
            _ => {}
        }
        let id = if ref_count.get(ks.reference.as_str()).copied().unwrap_or(0) > 1 {
            format!("{}{}", ks.reference, unit_suffix(ks.unit))
        } else {
            ks.reference.clone()
        };
        // Two placed symbols that resolve to the same id (a duplicated
        // reference, or two instances of one unit) would otherwise silently
        // overwrite each other in every id-keyed lookup downstream.
        let mut id = id;
        if !taken_ids.insert(id.clone()) {
            let base = id.clone();
            let mut suffix = 2;
            loop {
                id = format!("{base}_{suffix}");
                if taken_ids.insert(id.clone()) {
                    break;
                }
                suffix += 1;
            }
            import_diagnostics.push(format!(
                "duplicate reference: {} ({} unit {}) collides with another placed symbol; the second instance is imported as {}",
                ks.reference, ks.lib_id, ks.unit, id
            ));
        }
        components.push(ProjectComponent {
            id,
            kind,
            value,
            value_text: ks.value.clone(),
            ac_mag: 1.0,
            ac_phase: 0.0,
            params,
            wave: if kind == ComponentKind::VoltageSource {
                Some(SourceWaveform::Dc)
            } else {
                None
            },
            sense: ks.sense.clone(),
            nets,
            x: ks.at.0,
            y: ks.at.1,
            rotation: 0.0,
            pin_pts,
            pin_labels,
            shapes: ks.shapes.clone(),
            wiper: 0.5,
            closed: false,
            synthetic: false,
        });
    }

    // 03-A11: only markers that actually opened a pin are reported as having
    // done so. A marker that matched nothing is reported as *that* — it is a
    // construct the user placed and nothing happened, which is worth a line of
    // its own rather than being folded into a count that says otherwise.
    if !matched_markers.is_empty() {
        import_diagnostics.push(format!(
            "{} deliberate no_connect marker(s) retained as open pins",
            matched_markers.len()
        ));
    }
    let stray = no_connects.len() - matched_markers.len();
    if stray > 0 {
        // Measured on a real KiCad 10 sheet, `cm5_minima/CM5.kicad_sch`: 67
        // markers, 7 of them on a pin, **60** at the far end of a wire stub —
        // and `kicad-cli 10.0.6` names exactly 7 `unconnected-(…)` nets there,
        // the same 7. So the importer and the oracle agree: a marker off the pin
        // endpoint changes no net, and the wording says exactly that and
        // nothing more.
        import_diagnostics.push(format!(
            "{stray} no_connect marker(s) sit on a wire rather than on a pin; they changed no net"
        ));
    }

    // A pad with nothing on the other end used to get a fabricated `N<n>`
    // name and no diagnostic at all, so a missing wire was invisible until the
    // solver failed with a "matrix is singular" that names no pad. Decision
    // 03-D2, variant A: take the name from the pad, exactly as KiCAD builds it
    // (`unconnected-(REF-PadN)`, or `unconnected-(REF-NAME-PadN)` when the
    // library pin carries a name), *and* report the pad by reference and pin
    // number. The name is what makes the pin traceable through every report
    // that prints nets; the diagnostic is what makes it visible at import
    // time, because the solver's own error cannot name the pad.
    //
    // Measured against `kicad-cli 10.0.6`: 623 of the 668 nets on the 19 KiCAD
    // 10 template projects (93.3 %) are single-pad, and all 623 are named
    // `unconnected-(…)` there; on the Polivoks fixture all 27 of KiCAD's
    // `unconnected-(…)` nets sit on a `no_connect` marker, which keeps the
    // empty net and produces no diagnostic.
    let mut named_pins: Vec<(usize, usize, String, String, String)> = Vec::new();
    for (ci, c) in components.iter().enumerate() {
        for (pi, net) in c.nets.iter().enumerate() {
            if net.is_empty() {
                continue;
            }
            let label = c.pin_labels.get(pi).cloned().unwrap_or_default();
            let (num, name) = label.split_once(':').unwrap_or((label.as_str(), ""));
            named_pins.push((ci, pi, c.id.clone(), num.to_string(), name.to_string()));
        }
    }
    let mut pins_per_net: HashMap<&str, usize> = HashMap::new();
    for c in &components {
        for net in &c.nets {
            if !net.is_empty() {
                *pins_per_net.entry(net.as_str()).or_default() += 1;
            }
        }
    }
    let mut taken_names: std::collections::HashSet<String> = net_name.values().cloned().collect();
    let mut renamed: Vec<(String, String, String, String, String)> = Vec::new();
    for (ci, pi, id, num, pin_name) in &named_pins {
        let net = components[*ci].nets[*pi].clone();
        if pins_per_net.get(net.as_str()).copied().unwrap_or(0) != 1 {
            continue;
        }
        // A name the sheet declared wins over ours: a label sitting on a single
        // pad still names that net, which is what KiCAD does too.
        if !invented_nets.contains(&net) {
            continue;
        }
        let middle = if pin_name.is_empty() {
            String::new()
        } else {
            format!("{pin_name}-")
        };
        let mut kicad_name = format!("unconnected-({id}-{middle}Pad{num})");
        // Two placed symbols sharing one reference can hold the same pad
        // number on two separate nets; the `duplicate reference` diagnostic
        // above already reports that, so only the token has to stay unique.
        if !taken_names.insert(kicad_name.clone()) {
            let base = kicad_name.clone();
            let mut suffix = 2;
            loop {
                kicad_name = format!("{base}_{suffix}");
                if taken_names.insert(kicad_name.clone()) {
                    break;
                }
                suffix += 1;
            }
        }
        renamed.push((
            components[*ci].nets[*pi].clone(),
            kicad_name.clone(),
            id.clone(),
            num.clone(),
            pin_name.clone(),
        ));
    }
    if !renamed.is_empty() {
        let map: HashMap<&str, &str> = renamed
            .iter()
            .map(|(old, new, ..)| (old.as_str(), new.as_str()))
            .collect();
        for c in &mut components {
            for net in &mut c.nets {
                if let Some(new) = map.get(net.as_str()) {
                    *net = (*new).to_string();
                }
            }
        }
        for name in net_name.values_mut() {
            if let Some(new) = map.get(name.as_str()) {
                *name = (*new).to_string();
            }
        }
        for (old, new, id, num, pin_name) in &renamed {
            let shown = if pin_name.is_empty() {
                String::new()
            } else {
                format!(" ({pin_name})")
            };
            import_diagnostics.push(format!(
                "dangling pin {id}.{num}{shown}: it is the only pin on its net, called {old} here and {new} by KiCAD; nothing on the sheet connects it"
            ));
        }
    }

    // A hidden supply pin that is the only pin on its net is the one hidden-pin
    // case a reader genuinely cannot see on the sheet: say so explicitly.
    for (reference, lib_id, num, name, net) in &hidden_pin_nets {
        if net.is_empty() {
            continue;
        }
        let members = components
            .iter()
            .flat_map(|component| component.nets.iter())
            .filter(|candidate| *candidate == net)
            .count();
        if members <= 1 {
            import_diagnostics.push(format!(
                "hidden pin {num} ({name}) on {reference} ({lib_id}) is the only pin on net {net}; a supply pin is left open"
            ));
        }
    }

    // Idealize numeric power rails as DC sources to ground so the network is
    // solvable even when the real supply circuitry (regulators, DC/DC) is not
    // modeled.  One source per unique rail name.
    let mut rail_targets: HashMap<String, String> = HashMap::new();
    for ks in &ksyms {
        let Some(declared) = &ks.net_override else {
            continue;
        };
        if declared == "0" {
            continue;
        }
        let Some(point) = ks.pins.first() else {
            continue;
        };
        let index = reg.add(point.x, point.y);
        let root = reg.root(index);
        let actual = net_name
            .get(&root)
            .cloned()
            .unwrap_or_else(|| declared.clone());
        if let Some(previous) = rail_targets.insert(declared.clone(), actual.clone()) {
            if previous != actual {
                import_diagnostics.push(format!(
                    "rail conflict: power symbol {declared} maps to both {previous} and {actual}"
                ));
            }
            continue;
        }
        if actual == "0" {
            import_diagnostics.push(format!(
                "rail conflict: power symbol {declared} shares the reference-ground root; synthetic source skipped"
            ));
            continue;
        }
        let Some(volts) = rail_voltage(declared) else {
            continue;
        };
        if let Some(driver) = components.iter().find(|component| {
            !component.synthetic
                && component.kind == ComponentKind::VoltageSource
                && component.nets.first() == Some(&actual)
        }) {
            import_diagnostics.push(format!(
                "model-assumption: rail {declared} on net {actual} already has explicit source {}; synthetic source skipped",
                driver.id
            ));
            continue;
        }
        if actual != *declared {
            import_diagnostics.push(format!(
                "net-name conflict: power symbol {declared} uses explicit net name {actual}"
            ));
        }
        import_diagnostics.push(format!(
            "model-assumption: rail {declared} idealized as an ideal {volts} V source to net 0"
        ));
        let id: String = declared
            .chars()
            .map(|c| match c {
                '+' => 'P',
                '-' => 'N',
                c => c,
            })
            .collect();
        components.push(ProjectComponent {
            id: format!("V{id}"),
            kind: ComponentKind::VoltageSource,
            value: volts,
            value_text: format!("{volts}"),
            ac_mag: 0.0,
            ac_phase: 0.0,
            params: HashMap::new(),
            wave: Some(SourceWaveform::Dc),
            sense: String::new(),
            nets: vec![actual, "0".into()],
            x: ks.at.0,
            y: ks.at.1,
            rotation: 0.0,
            pin_pts: ks.pins.iter().map(|p| [p.x, p.y]).collect(),
            pin_labels: ks
                .pin_nums
                .iter()
                .zip(ks.pin_names.iter())
                .map(|(n, nm)| pin_label(n, nm))
                .collect(),
            shapes: Vec::new(),
            wiper: 0.5,
            closed: false,
            synthetic: true,
        });
    }

    // Keep the original wire geometry so the schematic can be drawn to scale,
    // plus the net each segment belongs to (for voltage colouring).
    let sketch: Vec<[f64; 4]> = wire_segments
        .iter()
        .map(|(a, b)| [a.0, a.1, b.0, b.1])
        .collect();
    let sketch_nets: Vec<String> = wire_segments
        .iter()
        .map(|(a, _)| {
            let idx = reg.add(a.0, a.1);
            let r = reg.root(idx);
            net_name.get(&r).cloned().unwrap_or_default()
        })
        .collect();

    Ok(Project {
        title: "Imported from KiCAD".into(),
        components,
        wires: Vec::new(),
        sketch,
        sketch_nets,
        labels: net_labels,
        no_connects,
        import_diagnostics,
        partial,
        tran: None,
        ac: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r##"
(kicad_sch (version 20230121) (generator kicad_sch)
  (symbol (lib_id "Device:R") (at 100 100 0)
    (property "Reference" "R1")
    (property "Value" "1k")
    (pin "1" (at 95 100 180))
    (pin "2" (at 105 100 0)))
  (symbol (lib_id "Device:C") (at 200 100 0)
    (property "Reference" "C1")
    (property "Value" "10uF")
    (pin "1" (at 195 100 180))
    (pin "2" (at 205 100 0)))
  (symbol (lib_id "power:GND") (at 205 150 0)
    (property "Reference" "#PWR01")
    (pin "1" (at 205 145 270)))
  (wire (pts (xy 105 100) (xy 195 100)))
  (wire (pts (xy 205 100) (xy 205 145)))
)
"##;

    /// An op-amp symbol whose supply pins are hidden: they carry no
    /// coordinates, so the importer must say so instead of dropping them.
    const HIDDEN_POWER: &str = r##"
(kicad_sch (version 20230121) (generator kicad_sch)
  (lib_symbols
    (symbol "OpAmp:TL072"
      (symbol "TL072_1_1"
        (pin passive line (at -5.08 0 0) (length 2.54) hide
          (name "-" (effects (font (size 1.27 1.27)))) (number "1"))
        (pin input line (at 0 5.08 270) (length 2.54)
          (name "+" (effects (font (size 1.27 1.27)))) (number "2"))
        (pin power_in line (at 0 -7.62 90) (length 2.54) hide
          (name "V+" (effects (font (size 1.27 1.27)))) (number "3"))
        (pin power_in line (at 0 7.62 270) (length 2.54) hide
          (name "V-" (effects (font (size 1.27 1.27)))) (number "4")))))
  (symbol (lib_id "OpAmp:TL072") (at 100 100 0)
    (property "Reference" "U1")
    (property "Value" "TL072")
    (pin "2" (at 100 105.08 270))
    (pin "1" (at 94.92 100 0) hide)
    (pin "3" (at 100 92.38 90) hide)
    (pin "4" (at 100 107.62 270) hide))
  (symbol (lib_id "power:GND") (at 100 110 0)
    (property "Reference" "#PWR01")
    (pin "1" (at 100 105 270)))
  (symbol (lib_id "Device:R") (at 60 100 0)
    (property "Reference" "R1")
    (property "Value" "1k")
    (pin "1" (at 55 100 180))
    (pin "2" (at 65 100 0)))
  (wire (pts (xy 100 105) (xy 100 110)))
  (wire (pts (xy 65 100) (xy 100 100)))
)
"##;

    #[test]
    fn hidden_power_pins_are_reported_as_unconnected() {
        let p = parse_kicad_sch(HIDDEN_POWER).unwrap();
        let hidden: Vec<_> = p
            .import_diagnostics
            .iter()
            .filter(|d| d.contains("hidden power_in pin"))
            .collect();
        assert_eq!(hidden.len(), 2, "{:?}", p.import_diagnostics);
        assert!(hidden.iter().all(|d| d.contains("U1")), "{hidden:?}");
        assert!(hidden.iter().any(|d| d.contains("V+")), "{hidden:?}");
        assert!(hidden.iter().any(|d| d.contains("V-")), "{hidden:?}");
        // The symbol itself is still imported (inert connector: this test deck
        // has no op-amp model), the point is the hidden-pin report.
        assert!(p.components.len() >= 3, "{:?}", p.components.len());
    }

    #[test]
    fn a_visible_symbol_raises_no_hidden_pin_diagnostic() {
        let p = parse_kicad_sch(SAMPLE).unwrap();
        assert!(
            !p.import_diagnostics
                .iter()
                .any(|d| d.contains("hidden power_in pin")),
            "{:?}",
            p.import_diagnostics
        );
    }

    #[test]
    fn a_symbol_at_an_angle_that_is_not_a_multiple_of_90_is_reported() {
        // The placer only knows 0/90/180/270, so a 45 deg instance is drawn as if
        // it were 0 deg. That must be said out loud, not silently wrong.
        let text = SAMPLE.replace("(at 100 100 0)", "(at 100 100 45)");
        let p = parse_kicad_sch(&text).unwrap();
        assert!(
            p.import_diagnostics
                .iter()
                .any(|d| d.contains("R1") && d.contains("45 deg") && d.contains("0 deg")),
            "{:?}",
            p.import_diagnostics
        );
        // 90 deg and 0 deg are fine, and 0.0001 deg of float noise is not a
        // reason to complain.
        assert!(
            !parse_kicad_sch(SAMPLE)
                .unwrap()
                .import_diagnostics
                .iter()
                .any(|d| d.contains("multiple of 90")),
            "a 0 deg symbol must stay silent"
        );
        let text = SAMPLE.replace("(at 100 100 0)", "(at 100 100 90)");
        assert!(
            !parse_kicad_sch(&text)
                .unwrap()
                .import_diagnostics
                .iter()
                .any(|d| d.contains("multiple of 90")),
            "a 90 deg symbol must stay silent"
        );
    }

    #[test]
    fn kicad_imports_rc_divider() {
        let p = parse_kicad_sch(SAMPLE).unwrap();
        // R1, C1, and the GND symbol
        assert_eq!(p.components.len(), 3);
        let kinds: Vec<_> = p.components.iter().map(|c| c.kind).collect();
        assert!(kinds.contains(&ComponentKind::Resistor));
        assert!(kinds.contains(&ComponentKind::Capacitor));
        assert!(kinds.contains(&ComponentKind::Ground));
        // R1 value parsed to 1000 ohms
        let r = p.components.iter().find(|c| c.id == "R1").unwrap();
        assert!((r.value - 1000.0).abs() < 1e-9, "got {}", r.value);
        // C1 value parsed to 10uF
        let c = p.components.iter().find(|c| c.id == "C1").unwrap();
        assert!((c.value - 10e-6).abs() < 1e-12, "got {}", c.value);
        // R1 pin1 and pin2 on different nets, one shared with C1 pin1
        assert_ne!(r.nets[0], r.nets[1]);
        assert_eq!(r.nets.len(), 2);
        // the net between R1.2 and C1.1 must be shared
        let c1 = p.components.iter().find(|c| c.id == "C1").unwrap();
        assert!(
            r.nets.contains(&c1.nets[0]),
            "{:?} vs {:?}",
            r.nets,
            c1.nets
        );
        // compile must succeed and ground net present
        let sch = p.compile().unwrap();
        assert_eq!(sch.nets[0].name, "0");
    }

    const SAMPLE8: &str = r##"
(kicad_sch (version 20230912) (generator kicad_sch)
  (symbol (lib_id "Device:V") (instances (project (path "/") (symbol (at 50 50 0)
    (property "Reference" "V1")
    (property "Value" "5V")
    (pin "1" (at 45 50 180))
    (pin "2" (at 55 50 0))))))
  (symbol (lib_id "Device:R") (instances (project (path "/") (symbol (at 120 50 0)
    (property "Reference" "R1")
    (property "Value" "2.2k")
    (pin "1" (at 115 50 180))
    (pin "2" (at 125 50 0))))))
  (symbol (lib_id "power:GND") (instances (project (path "/") (symbol (at 55 80 0)
    (property "Reference" "#PWR01")
    (pin "1" (at 55 75 270))))))
  (wire (pts (xy 55 50) (xy 115 50)))
  (wire (pts (xy 125 50) (xy 125 80)))
  (wire (pts (xy 55 75) (xy 125 80)))
)
"##;

    #[test]
    fn kicad8_nested_instance() {
        let p = parse_kicad_sch(SAMPLE8).unwrap();
        let kinds: Vec<_> = p.components.iter().map(|c| c.kind).collect();
        assert!(kinds.contains(&ComponentKind::VoltageSource));
        assert!(kinds.contains(&ComponentKind::Resistor));
        assert!(kinds.contains(&ComponentKind::Ground));
        let v = p.components.iter().find(|c| c.id == "V1").unwrap();
        assert!((v.value - 5.0).abs() < 1e-9, "got {}", v.value);
        let r = p.components.iter().find(|c| c.id == "R1").unwrap();
        assert!((r.value - 2200.0).abs() < 1e-6, "got {}", r.value);
        let sch = p.compile().unwrap();
        assert_eq!(sch.nets[0].name, "0");
        let dc = crate::solver::solve_dc(&sch);
        assert!(dc.is_ok(), "DC should solve for kicad8 sample");
    }

    const SAMPLE_LABEL: &str = r##"
(kicad_sch (version 20230121) (generator kicad_sch)
  (symbol (lib_id "Device:R") (at 100 100 0)
    (property "Reference" "R1")
    (property "Value" "1k")
    (pin "1" (at 95 100 180))
    (pin "2" (at 105 100 0)))
  (symbol (lib_id "Device:R") (at 200 100 0)
    (property "Reference" "R2")
    (property "Value" "1k")
    (pin "1" (at 195 100 180))
    (pin "2" (at 205 100 0)))
  (symbol (lib_id "power:GND") (at 205 150 0)
    (property "Reference" "#PWR01")
    (pin "1" (at 205 145 270)))
  (global_label "VOUT" (at 150 100 0))
  (wire (pts (xy 105 100) (xy 195 100)))
  (wire (pts (xy 205 100) (xy 205 145)))
)
"##;

    #[test]
    fn kicad_global_label_midwire_names_net() {
        let p = parse_kicad_sch(SAMPLE_LABEL).unwrap();
        let sch = p.compile().unwrap();
        // The net between R1.2 and R2.1 (wire 105..195) carries the "VOUT" label.
        let names: Vec<&str> = sch.nets.iter().map(|n| n.name.as_str()).collect();
        assert!(names.contains(&"VOUT"), "nets: {:?}", names);
        let r1 = p.components.iter().find(|c| c.id == "R1").unwrap();
        let r2 = p.components.iter().find(|c| c.id == "R2").unwrap();
        assert!(
            r1.nets.contains(&"VOUT".to_string()),
            "R1 nets {:?}",
            r1.nets
        );
        assert!(
            r2.nets.contains(&"VOUT".to_string()),
            "R2 nets {:?}",
            r2.nets
        );
    }

    // KiCad 9/10 style: pins carry only UUIDs; geometry comes from lib_symbols,
    // and +12V is a named rail (not ground).
    const SAMPLE10: &str = r##"
(kicad_sch (version 20260306) (generator "eeschema") (generator_version "10.0")
  (lib_symbols
    (symbol "Device:R"
      (symbol "R_0_1" (rectangle (start -1.016 -2.54) (end 1.016 2.54)))
      (symbol "R_1_1"
        (pin passive line (at 0 3.81 270) (length 1.27) (number "1"))
        (pin passive line (at 0 -3.81 90) (length 1.27) (number "2"))))
    (symbol "power:+12V"
      (property "Reference" "#PWR01" (at 0 -3.81 0))
      (property "Value" "+12V" (at 0 3.556 0))
      (symbol "+12V_1_1" (pin power_in line (at 0 0 90) (length 0) (number "1"))))
    (symbol "power:GND"
      (property "Reference" "#PWR02" (at 0 -6.35 0))
      (property "Value" "GND" (at 0 -3.81 0))
      (symbol "GND_1_1" (pin power_in line (at 0 0 90) (length 0) (number "1")))))
  (symbol (lib_id "Device:R") (at 100 100 0)
    (property "Reference" "R1") (property "Value" "10k")
    (pin "1" (uuid aaa)) (pin "2" (uuid bbb)))
  (symbol (lib_id "power:+12V") (at 100 90 0)
    (property "Reference" "#PWR01") (property "Value" "+12V")
    (pin "1" (uuid ccc)))
  (symbol (lib_id "power:GND") (at 100 110 0)
    (property "Reference" "#PWR02") (property "Value" "GND")
    (pin "1" (uuid ddd)))
  (wire (pts (xy 100 96.19) (xy 100 90)))
  (wire (pts (xy 100 103.81) (xy 100 110)))
)
"##;

    #[test]
    fn kicad10_lib_geometry_and_rails() {
        let p = parse_kicad_sch(SAMPLE10).unwrap();
        // R1 + ground marker + +12V power marker + ideal +12V rail source.
        assert_eq!(p.components.len(), 4);
        let pwr = p
            .components
            .iter()
            .find(|c| c.kind == ComponentKind::Power)
            .expect("rail marker");
        assert_eq!(pwr.nets, vec!["+12V".to_string()], "power marker nets");
        assert_eq!(pwr.pin_pts.len(), 1, "power marker pin");
        let r = p.components.iter().find(|c| c.id == "R1").unwrap();
        assert!((r.value - 10000.0).abs() < 1e-6, "got {}", r.value);
        assert!(r.nets.contains(&"+12V".to_string()), "R1 nets {:?}", r.nets);
        assert!(r.nets.contains(&"0".to_string()), "R1 nets {:?}", r.nets);
        // Geometry is preserved for faithful rendering: R1 pin1 at (100, 96.19),
        // pin2 at (100, 103.81), plus the two wire segments.
        assert_eq!(r.pin_pts.len(), 2, "pin points {:?}", r.pin_pts);
        assert!(
            (r.pin_pts[0][1] - 96.19).abs() < 1e-6,
            "pin {:?}",
            r.pin_pts
        );
        assert_eq!(p.sketch.len(), 2, "sketch {:?}", p.sketch);
        let rail = p
            .components
            .iter()
            .find(|c| c.kind == ComponentKind::VoltageSource)
            .expect("rail source");
        assert!(
            (rail.value - 12.0).abs() < 1e-9,
            "rail volts {}",
            rail.value
        );
        assert_eq!(rail.nets, vec!["+12V".to_string(), "0".to_string()]);
        let sch = p.compile().unwrap();
        let names: Vec<&str> = sch.nets.iter().map(|n| n.name.as_str()).collect();
        assert!(names.contains(&"+12V"), "nets {:?}", names);
        // The +12V node is driven to 12 V by the ideal rail source.
        let dc = crate::solver::solve_dc(&sch).unwrap();
        assert!(
            (dc.node_voltages[1] - 12.0).abs() < 1e-6,
            "v(+12V)={}",
            dc.node_voltages[1]
        );
    }

    const SAMPLE_MULTI: &str = r##"
(kicad_sch (version 20260306) (generator "eeschema")
  (lib_symbols
    (symbol "Amplifier_Operational:TL072"
      (symbol "TL072_1_1"
        (pin input line (at -7.62 2.54 0) (length 2.54) (name "+") (number "3"))
        (pin input line (at -7.62 -2.54 0) (length 2.54) (name "-") (number "2"))
        (pin output line (at 7.62 0 180) (length 2.54) (name "~") (number "1")))
      (symbol "TL072_2_1"
        (pin input line (at -7.62 2.54 0) (length 2.54) (name "+") (number "5"))
        (pin input line (at -7.62 -2.54 0) (length 2.54) (name "-") (number "6"))
        (pin output line (at 7.62 0 180) (length 2.54) (name "~") (number "7")))))
  (symbol (lib_id "Amplifier_Operational:TL072") (at 100 100 0) (unit 1)
    (property "Reference" "U1") (property "Value" "TL072")
    (pin "3" (uuid a)) (pin "2" (uuid b)) (pin "1" (uuid c)))
  (symbol (lib_id "Amplifier_Operational:TL072") (at 100 130 0) (unit 2)
    (property "Reference" "U1") (property "Value" "TL072")
    (pin "5" (uuid d)) (pin "6" (uuid e)) (pin "7" (uuid f)))
  (wire (pts (xy 107.62 100) (xy 107.62 130)))
)
"##;

    #[test]
    fn multi_unit_parts_get_unit_letters() {
        let p = parse_kicad_sch(SAMPLE_MULTI).unwrap();
        let ids: Vec<&str> = p.components.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, vec!["U1A", "U1B"], "ids {:?}", ids);
        let a = p.components.iter().find(|c| c.id == "U1A").unwrap();
        assert_eq!(
            a.pin_labels,
            vec!["3:+", "2:-", "1"],
            "labels {:?}",
            a.pin_labels
        );
        assert_eq!(a.pin_pts.len(), 3);
    }

    #[test]
    fn unknown_symbol_is_kept_as_connector() {
        // Custom parts (e.g. a manufacturer slide switch) have no electrical
        // model, but must still be drawn with their symbol and pins.
        let src = r##"
(kicad_sch (version 20230121) (generator kicad_sch)
  (symbol (lib_id "PS-22F03BU-250G:PS-22F03BU-250G") (at 50 50 0)
    (property "Reference" "S1") (property "Value" "PS-22F03BU-250G")
    (pin "1" (at 45 50 180)) (pin "2" (at 55 50 0))))
"##;
        let p = parse_kicad_sch(src).unwrap();
        let s1 = p.components.iter().find(|c| c.id == "S1").expect("S1 kept");
        assert_eq!(s1.kind, ComponentKind::Connector);
        assert_eq!(s1.pin_pts.len(), 2, "pins {:?}", s1.pin_pts);
    }

    #[test]
    fn potentiometer_taper_value_parses() {
        let src = r##"
(kicad_sch (version 20230121) (generator kicad_sch)
  (symbol (lib_id "Device:R_Potentiometer") (at 100 100 0)
    (property "Reference" "RV1") (property "Value" "B100k")
    (pin "1" (at 95 100 180)) (pin "2" (at 100 95 90)) (pin "3" (at 105 100 0)))
  (symbol (lib_id "Device:R_Potentiometer") (at 200 100 0)
    (property "Reference" "RV2") (property "Value" "B->A100k")
    (pin "1" (at 195 100 180)) (pin "2" (at 200 95 90)) (pin "3" (at 205 100 0)))
)
"##;
        let p = parse_kicad_sch(src).unwrap();
        for id in ["RV1", "RV2"] {
            let rv = p.components.iter().find(|c| c.id == id).unwrap();
            assert_eq!(rv.kind, ComponentKind::Potentiometer);
            assert!((rv.value - 1e5).abs() < 1.0, "{id} value {}", rv.value);
        }
    }

    #[test]
    fn device_led_is_led_not_inductor() {
        let src = r##"
(kicad_sch (version 20230121) (generator kicad_sch)
  (symbol (lib_id "Device:LED") (at 100 100 0)
    (property "Reference" "D1") (property "Value" "LED")
    (pin "1" (at 95 100 180)) (pin "2" (at 105 100 0)))
)
"##;
        let p = parse_kicad_sch(src).unwrap();
        assert_eq!(p.components[0].kind, ComponentKind::Led);
        // LED compiles to a diode with a ~1.9 V forward drop.
        let sch = p.compile().unwrap();
        match &sch.components[0] {
            crate::Component::Diode { is, vt, .. } => {
                assert!((*vt - 0.0517).abs() < 1e-6, "vt {vt}");
                assert!(*is < 1e-15, "is {is}");
            }
            _ => panic!("expected diode"),
        }
    }

    #[test]
    fn opamp_maps_to_high_gain_vcvs() {
        // TL072-style symbol: pins 1(out), 2(-), 3(+); unit 1 of a dual op-amp.
        let src = r##"
(kicad_sch (version 20260306) (generator "eeschema") (generator_version "10.0")
  (lib_symbols
    (symbol "Amplifier_Operational:TL072"
      (symbol "TL072_1_1"
        (pin output line (at 0 0 180) (length 0) (name "~") (number "1"))
        (pin input line (at -5 2 0) (length 0) (name "-") (number "2"))
        (pin input line (at -5 -2 0) (length 0) (name "+") (number "3")))
      (symbol "TL072_3_1"
        (pin power_in line (at 0 -7 90) (length 0) (name "V-") (number "4"))
        (pin power_in line (at 0 7 270) (length 0) (name "V+") (number "8")))))
  (symbol (lib_id "Amplifier_Operational:TL072") (unit 1) (at 100 100 0)
    (property "Reference" "U1") (property "Value" "TL072")
    (pin "1" (uuid a)) (pin "2" (uuid b)) (pin "3" (uuid c)))
)
"##;
        let p = parse_kicad_sch(src).unwrap();
        let u = p.components.iter().find(|c| c.id == "U1").unwrap();
        assert_eq!(u.kind, ComponentKind::OpAmp);
        // Electrical pins are [ +, -, out ] then any extras.
        assert!(u.nets.len() >= 3);
        let sch = p.compile().unwrap();
        // The op-amp macro-model is an input resistor plus a VCVS.
        assert!(
            sch.components
                .iter()
                .any(|c| matches!(c, crate::Component::Resistor { .. }))
        );
        match sch.components.iter().find_map(|c| match c {
            crate::Component::Vcvs {
                gain,
                n1,
                n2,
                c1,
                c2,
                ..
            } => Some((*gain, *n1, *n2, *c1, *c2)),
            _ => None,
        }) {
            Some((gain, n1, n2, c1, c2)) => {
                assert!(gain > 1e4, "gain {gain}");
                assert_eq!(n2, 0, "op-amp output is referenced to ground");
                assert_ne!(n1, 0, "output node is a real node");
                assert_ne!(c1, c2, "in+ and in- must be different nodes");
            }
            None => panic!("expected VCVS for op-amp"),
        }
    }

    #[test]
    fn rejects_non_kicad_and_unterminated_schematics() {
        for source in ["hello", "(garbage (x 1))", "(kicad_sch) (kicad_sch)"] {
            assert!(parse_kicad_sch(source).is_err(), "{source}");
        }
        let unterminated = parse_kicad_sch("(kicad_sch (property \"unterminated)))").unwrap_err();
        assert!(unterminated.contains("unterminated quoted string"));
    }

    /// A sheet with no symbols used to be a hard error. It is a valid KiCAD
    /// project — four of the 19 templates KiCAD ships are exactly that — so it
    /// now imports and says so (decision 03-D1, variant C).
    #[test]
    fn a_sheet_with_no_symbols_imports_and_is_marked_partial() {
        let project = parse_kicad_sch("(kicad_sch (version 20260306))").unwrap();
        assert!(project.components.is_empty());
        assert!(
            project
                .import_diagnostics
                .iter()
                .any(|d| d.contains("no symbols")),
            "{:?}",
            project.import_diagnostics
        );
        assert!(!project.is_complete());
    }

    #[test]
    fn parser_decodes_escapes_and_hex_coordinates() {
        let source = r#"(kicad_sch
  (symbol (lib_id "Device:R") (at 0x10 20 0)
    (property "Reference" "R1") (property "Value" "1\"k")
    (pin "1" (at 16 20 0)) (pin "2" (at 26 20 0))))"#;
        let project = parse_kicad_sch(source).unwrap();
        assert_eq!(project.components[0].value_text, "1\"k");
        assert_eq!(project.components[0].x, 16.0);
    }

    #[test]
    fn label_near_wire_endpoint_does_not_short_the_net() {
        let source = r#"(kicad_sch
  (symbol (lib_id "Device:R") (at 100 100 0)
    (property "Reference" "R1") (property "Value" "1k")
    (pin "1" (at 100 100 0)) (pin "2" (at 110 100 0)))
  (symbol (lib_id "Device:R") (at 200 100 0)
    (property "Reference" "R2") (property "Value" "1k")
    (pin "1" (at 200 100 0)) (pin "2" (at 210 100 0)))
  (wire (pts (xy 100 100) (xy 130 100)))
  (wire (pts (xy 170 100) (xy 200 100)))
  (label "DATA[0]" (at 130.1 100 0))
  (label "DATA[0]" (at 170 100 0)))"#;
        let project = parse_kicad_sch(source).unwrap();
        let r1 = project
            .components
            .iter()
            .find(|component| component.id == "R1")
            .unwrap();
        let r2 = project
            .components
            .iter()
            .find(|component| component.id == "R2")
            .unwrap();
        assert_ne!(r1.nets[0], r2.nets[0]);
        assert_eq!(r2.nets[0], "DATA[0]");
    }

    #[test]
    fn bilateral_near_labels_do_not_attach_or_short() {
        let source = r#"(kicad_sch
  (symbol (lib_id "Device:R") (at 100 100 0)
    (property "Reference" "R1") (property "Value" "1k")
    (pin "1" (at 100 100 0)) (pin "2" (at 110 100 0)))
  (symbol (lib_id "Device:R") (at 200 100 0)
    (property "Reference" "R2") (property "Value" "1k")
    (pin "1" (at 200 100 0)) (pin "2" (at 210 100 0)))
  (wire (pts (xy 100 100) (xy 130 100)))
  (wire (pts (xy 170 100) (xy 200 100)))
  (label "LEFT" (at 130.1 100 0))
  (label "RIGHT" (at 169.9 100 0)))"#;
        let project = parse_kicad_sch(source).unwrap();
        let r1 = project
            .components
            .iter()
            .find(|component| component.id == "R1")
            .unwrap();
        let r2 = project
            .components
            .iter()
            .find(|component| component.id == "R2")
            .unwrap();
        assert_ne!(r1.nets[0], r2.nets[0]);
        assert_ne!(r1.nets[0], "LEFT");
        assert_ne!(r2.nets[0], "RIGHT");
    }

    #[test]
    fn incompatible_device_topologies_are_retained_as_connectors() {
        let cases = [
            ("Device:Q_NJFET_GDS", "Q2", &["G", "D", "S"][..]),
            (
                "Connector_Generic:Conn_01x03",
                "J1",
                &["+", "-", "SHIELD"][..],
            ),
            (
                "Connector_Audio:AudioJack3_Ground_SwitchTR",
                "Jack1",
                &["G", "TN", "R"][..],
            ),
            ("Diode:BAV99", "D1", &["A", "K", "K"][..]),
            (
                "Amplifier_Instrumentation:AD623",
                "U1",
                &["BAL1", "-", "+", "Vs-", "BAL2", "", "Vs+", "Id"][..],
            ),
        ];
        for (lib_id, reference, names) in cases {
            let names: Vec<String> = names.iter().map(|name| (*name).to_string()).collect();
            let (kind, order, diagnostic) = classify_pins(lib_id, reference, "", None, &names);
            assert_eq!(kind, ComponentKind::Connector, "{lib_id}");
            assert_eq!(order, (0..names.len()).collect::<Vec<_>>(), "{lib_id}");
            assert!(diagnostic.is_some(), "{lib_id}");
        }
    }

    #[test]
    fn mosfet_nmos_uses_named_pins_and_level_one_parameters() {
        let source = r##"(kicad_sch (version 20260306) (generator "eeschema")
  (lib_symbols
    (symbol "Device:Q_NMOS_GDS"
      (symbol "Q_NMOS_GDS_1_1"
        (pin input line (at -5 0 0) (length 0) (name "G") (number "1"))
        (pin passive line (at 5 -2.54 0) (length 0) (name "D") (number "2"))
        (pin passive line (at 5 2.54 0) (length 0) (name "S") (number "3")))))
  (symbol (lib_id "Device:Q_NMOS_GDS") (at 100 100 0)
    (property "Reference" "Q1") (property "Value" "2N7002")
    (property "VTO" "0.85") (property "KP" "4e-5")
    (property "LAMBDA" "0.01") (property "GAMMA" "0.4")
    (property "PHI" "0.7") (property "W" "200u") (property "L" "2u")
    (pin "1" (uuid a)) (pin "2" (uuid b)) (pin "3" (uuid c))))
"##;
        let project = parse_kicad_sch(source).unwrap();
        let q = project
            .components
            .iter()
            .find(|component| component.id == "Q1")
            .unwrap();
        assert_eq!(q.kind, ComponentKind::Mosfet);
        assert_eq!(q.pin_labels, vec!["2:D", "1:G", "3:S", "3:S"]);
        assert_eq!(q.nets[2], q.nets[3]);
        assert_eq!(q.pin_pts[2], q.pin_pts[3]);
        assert_eq!(q.params.get("TYPE").copied(), Some(1.0));
        assert_eq!(q.params.get("VTH").copied(), Some(0.85));
        assert_eq!(q.params.get("KP").copied(), Some(4e-5));
        assert_eq!(q.params.get("LAMBDA").copied(), Some(0.01));
        assert_eq!(q.params.get("GAMMA").copied(), Some(0.4));
        assert_eq!(q.params.get("PHI").copied(), Some(0.7));
        assert!((q.params.get("W").copied().unwrap() - 200e-6).abs() < 1e-12);
        assert!((q.params.get("L").copied().unwrap() - 2e-6).abs() < 1e-12);
        assert!(
            project
                .import_diagnostics
                .iter()
                .any(|diagnostic| diagnostic.contains("bulk/body pin is absent"))
        );
        let schematic = project.compile().unwrap();
        let (nmos, vth, kp, w, l, n3, n4) = schematic
            .components
            .iter()
            .find_map(|component| match component {
                crate::Component::Mosfet {
                    nmos,
                    vth,
                    kp,
                    w,
                    l,
                    n3,
                    n4,
                    ..
                } => Some((*nmos, *vth, *kp, *w, *l, *n3, *n4)),
                _ => None,
            })
            .expect("compiled MOSFET");
        assert!(nmos);
        assert_eq!(vth, 0.85);
        assert_eq!(kp, 4e-5);
        assert!((w - 200e-6).abs() < 1e-12);
        assert!((l - 2e-6).abs() < 1e-12);
        assert_eq!(n4, Some(n3));
    }

    #[test]
    fn mosfet_pmos_uses_a_negative_default_threshold() {
        let source = r##"(kicad_sch (version 20260306) (generator "eeschema")
  (lib_symbols
    (symbol "Device:Q_PMOS_GDS"
      (symbol "Q_PMOS_GDS_1_1"
        (pin passive line (at 5 -2.54 0) (length 0) (name "D") (number "2"))
        (pin input line (at -5 0 0) (length 0) (name "G") (number "1"))
        (pin passive line (at 5 2.54 0) (length 0) (name "S") (number "3"))
        (pin passive line (at 0 5 270) (length 0) (name "B") (number "4")))))
  (symbol (lib_id "Device:Q_PMOS_GDS") (at 100 100 0)
    (property "Reference" "Q2") (property "Value" "IRF9540")
    (property "TYPE" "PMOS")
    (pin "2" (uuid a)) (pin "1" (uuid b)) (pin "3" (uuid c)) (pin "4" (uuid d))))
"##;
        let project = parse_kicad_sch(source).unwrap();
        let q = project
            .components
            .iter()
            .find(|component| component.id == "Q2")
            .unwrap();
        assert_eq!(q.kind, ComponentKind::Mosfet);
        assert_eq!(q.params.get("TYPE").copied(), Some(-1.0));
        assert!(q.params.get("VTH").copied().unwrap() < 0.0);
        assert_eq!(q.pin_labels, vec!["2:D", "1:G", "3:S", "4:B"]);
    }

    #[test]
    fn mosfet_name_patterns_are_classified_without_pin_order() {
        for (lib_id, value, nmos) in [
            ("Device:Q_NMOS_GDS", "2N7002", true),
            ("Transistor_FET:N-FET", "", true),
            ("Transistor_FET:P-FET", "", false),
            ("Device:Q", "BSS138", true),
            ("Device:Q", "AO3400", true),
            ("Device:Q", "IRF540", true),
            ("Device:Q", "IRF9540", false),
        ] {
            let names: Vec<String> = ["S", "D", "G"]
                .iter()
                .map(|name| (*name).to_string())
                .collect();
            let (kind, order, _) = classify_pins(lib_id, "Q1", value, None, &names);
            assert_eq!(kind, ComponentKind::Mosfet, "{lib_id} {value}");
            assert_eq!(order, vec![1, 2, 0], "{lib_id} {value}");
            assert_eq!(mosfet_polarity(lib_id, value, None), Some(nmos));
        }
    }

    #[test]
    fn unrecognized_mosfet_pins_are_diagnosed_instead_of_silently_accepted() {
        let names: Vec<String> = ["G", "X", "Y"]
            .iter()
            .map(|name| (*name).to_string())
            .collect();
        let (kind, order, diagnostic) =
            classify_pins("Device:Q_NMOS", "Q1", "2N7002", None, &names);
        assert_ne!(kind, ComponentKind::Mosfet);
        assert_eq!(order, vec![0, 1, 2]);
        let diagnostic = diagnostic.unwrap();
        assert!(diagnostic.contains("MOSFET pin mapping is unsupported"));
        assert!(diagnostic.contains("missing D terminal"));
        assert!(!diagnostic.contains("retained as Connector"));

        let names: Vec<String> = ["S", "G", "D", "X"]
            .iter()
            .map(|name| (*name).to_string())
            .collect();
        let (kind, order, diagnostic) =
            classify_pins("Device:Q_NMOS", "Q1", "2N7002", None, &names);
        assert_eq!(kind, ComponentKind::Mosfet);
        assert_eq!(order, vec![2, 1, 0, 3]);
        assert!(diagnostic.unwrap().contains("extra/unknown pin(s) [X]"));

        let source = r##"(kicad_sch (version 20260306) (generator "eeschema")
  (lib_symbols
    (symbol "Device:Q_NMOS"
      (symbol "Q_NMOS_1_1"
        (pin input line (at -5 0 0) (length 0) (name "G") (number "1"))
        (pin passive line (at 5 -2.54 0) (length 0) (name "X") (number "2"))
        (pin passive line (at 5 2.54 0) (length 0) (name "Y") (number "3")))))
  (symbol (lib_id "Device:Q_NMOS") (at 100 100 0)
    (property "Reference" "Q9") (property "Value" "2N7002")
    (pin "1" (uuid a)) (pin "2" (uuid b)) (pin "3" (uuid c))))
"##;
        let project = parse_kicad_sch(source).unwrap();
        let q = project
            .components
            .iter()
            .find(|component| component.id == "Q9")
            .unwrap();
        assert_ne!(q.kind, ComponentKind::Mosfet);
        assert!(project.import_diagnostics.iter().any(|diagnostic| {
            diagnostic.contains("Q9") && diagnostic.contains("MOSFET pin mapping is unsupported")
        }));
    }

    #[test]
    fn bjt_diode_and_connector_classification_is_stable() {
        let bjt_names: Vec<String> = ["E", "C", "B"]
            .iter()
            .map(|name| (*name).to_string())
            .collect();
        let (kind, order, diagnostic) =
            classify_pins("Transistor_BJT:BC847", "Q1", "BC847", None, &bjt_names);
        assert_eq!(kind, ComponentKind::Bjt);
        assert_eq!(order, vec![1, 2, 0]);
        assert!(diagnostic.is_none());

        let diode_names: Vec<String> = ["K", "A"].iter().map(|name| (*name).to_string()).collect();
        let (kind, order, diagnostic) =
            classify_pins("Device:D_Schottky", "D1", "1N5817", None, &diode_names);
        assert_eq!(kind, ComponentKind::Diode);
        assert_eq!(order, vec![1, 0]);
        assert!(diagnostic.is_none());

        let connector_names: Vec<String> =
            ["1", "2"].iter().map(|name| (*name).to_string()).collect();
        let (kind, order, diagnostic) = classify_pins(
            "Connector_Generic:Conn_01x02",
            "J1",
            "Conn_01x02",
            None,
            &connector_names,
        );
        assert_eq!(kind, ComponentKind::Connector);
        assert_eq!(order, vec![0, 1]);
        assert!(diagnostic.is_some());
    }

    #[test]
    fn polivoks_substitutions_are_diagnosed_and_net_tie_is_one_milliohm() {
        let project =
            parse_kicad_sch(include_str!("../tests/fixtures/Polivoks-Next-V4.kicad_sch")).unwrap();
        for id in ["D1", "FB1", "JackIN1", "JackOUT1"] {
            assert_eq!(
                project
                    .components
                    .iter()
                    .find(|component| component.id == id)
                    .unwrap()
                    .kind,
                ComponentKind::Connector,
                "{id}"
            );
        }
        for prefix in ["U3", "U5"] {
            let parts: Vec<_> = project
                .components
                .iter()
                .filter(|component| component.id.starts_with(prefix))
                .collect();
            assert!(!parts.is_empty(), "{prefix}");
            assert!(
                parts
                    .iter()
                    .all(|part| part.kind == ComponentKind::Connector)
            );
        }
        for marker in ["BAV99", "FerriteBead", "AudioJack3", "AD623"] {
            assert!(
                project
                    .import_diagnostics
                    .iter()
                    .any(|diagnostic| diagnostic.contains(marker)),
                "{marker}: {:?}",
                project.import_diagnostics
            );
        }
        let net_tie = project
            .components
            .iter()
            .find(|component| component.id == "NT1")
            .unwrap();
        assert!((net_tie.value - 1e-3).abs() < f64::EPSILON);
        let schematic = project.compile().unwrap();
        assert!(schematic.nets.iter().any(|net| net.name == "0"));
        assert!(schematic.nets.iter().any(|net| net.name == "GNDD"));
    }

    #[test]
    fn explicit_rail_driver_prevents_a_second_synthetic_source() {
        let source = r##"(kicad_sch
  (symbol (lib_id "Device:V") (at 100 100 0)
    (property "Reference" "V1") (property "Value" "5V")
    (pin "1" (at 95 100 0)) (pin "2" (at 105 100 0)))
  (symbol (lib_id "power:+5V") (at 95 100 0)
    (property "Reference" "#PWR01") (property "Value" "+5V")
    (pin "1" (at 95 100 0)))
  (symbol (lib_id "power:GND") (at 105 100 0)
    (property "Reference" "#PWR02") (property "Value" "GND")
    (pin "1" (at 105 100 0)))
  (wire (pts (xy 95 100) (xy 105 100))))"##;
        let project = parse_kicad_sch(source).unwrap();
        assert!(
            !project
                .components
                .iter()
                .any(|component| component.id == "VP5V")
        );
        assert_eq!(
            project
                .components
                .iter()
                .filter(|component| component.kind == ComponentKind::VoltageSource)
                .count(),
            1
        );
        assert!(
            project
                .import_diagnostics
                .iter()
                .any(|diagnostic| diagnostic.contains("synthetic source skipped"))
        );
    }

    #[test]
    fn ground_label_and_marker_share_one_net_identity() {
        let source = r##"(kicad_sch
  (symbol (lib_id "Device:R") (at 100 100 0)
    (property "Reference" "R1") (property "Value" "1k")
    (pin "1" (at 95 100 0)) (pin "2" (at 105 100 0)))
  (symbol (lib_id "power:GND") (at 105 100 0)
    (property "Reference" "#PWR01") (property "Value" "GND")
    (pin "1" (at 105 100 0)))
  (label "RETURN" (at 105 100 0)))"##;
        let project = parse_kicad_sch(source).unwrap();
        let resistor = &project.components[0];
        let ground = project
            .components
            .iter()
            .find(|component| component.id == "#PWR01")
            .unwrap();
        assert_eq!(resistor.nets[1], "RETURN");
        assert_eq!(ground.nets[0], "RETURN");
        assert!(
            project
                .import_diagnostics
                .iter()
                .any(|diagnostic| diagnostic.contains("net-name conflict"))
        );
        let schematic = project.compile().unwrap();
        assert!(schematic.nets.iter().any(|net| net.name == "0"));
        assert!(!schematic.nets.iter().any(|net| net.name == "RETURN"));
    }

    #[test]
    fn equal_ground_counts_have_deterministic_lexical_tie_break() {
        let source = r##"(kicad_sch
  (symbol (lib_id "Device:R") (at 100 100 0)
    (property "Reference" "R1") (property "Value" "1k")
    (pin "1" (at 95 100 0)) (pin "2" (at 105 100 0)))
  (symbol (lib_id "power:GNDA") (at 105 100 0)
    (property "Reference" "#PWR01") (property "Value" "GNDA")
    (pin "1" (at 105 100 0)))
  (symbol (lib_id "Device:R") (at 200 100 0)
    (property "Reference" "R2") (property "Value" "1k")
    (pin "1" (at 195 100 0)) (pin "2" (at 205 100 0)))
  (symbol (lib_id "power:GNDB") (at 205 100 0)
    (property "Reference" "#PWR02") (property "Value" "GNDB")
    (pin "1" (at 205 100 0))))"##;
        for _ in 0..32 {
            let project = parse_kicad_sch(source).unwrap();
            assert_eq!(project.components[0].nets[1], "0");
            assert_eq!(project.components[2].nets[1], "GNDB");
        }
    }

    #[test]
    fn malformed_power_and_excessive_nesting_return_errors() {
        let power = r##"(kicad_sch
  (symbol (lib_id "power:+12V") (at 10 20 0)
    (property "Reference" "#PWR01") (property "Value" "+12V")))"##;
        assert!(
            parse_kicad_sch(power)
                .unwrap_err()
                .contains("no electrical pins")
        );
        let depth = MAX_SEXPR_DEPTH + 1;
        let nested = format!("(kicad_sch {}x{})", "(".repeat(depth), ")".repeat(depth));
        assert!(
            parse_kicad_sch(&nested)
                .unwrap_err()
                .contains("nesting depth")
        );
    }

    #[test]
    fn unresolved_uuid_pin_is_retained_with_a_diagnostic() {
        let source = r#"(kicad_sch
  (symbol (lib_id "Custom:Part") (at 100 100 0)
    (property "Reference" "U1") (property "Value" "X")
    (pin "1" (uuid abc))))"#;
        let project = parse_kicad_sch(source).unwrap();
        assert_eq!(project.components.len(), 1);
        assert_eq!(project.components[0].kind, ComponentKind::Connector);
        assert!(project.components[0].pin_pts.is_empty());
        assert!(
            project
                .import_diagnostics
                .iter()
                .any(|diagnostic| diagnostic.contains("pin geometry is unavailable"))
        );
    }

    #[test]
    fn power_namespace_match_is_exact_and_ground_label_canonicalizes_to_zero() {
        let connector = r#"(kicad_sch
  (symbol (lib_id "MyPower:AudioJack3_Ground_SwitchTR") (at 10 20 0)
    (property "Reference" "J1") (property "Value" "Ground")
    (pin "1" (at 5 20 0))))"#;
        assert_eq!(
            parse_kicad_sch(connector).unwrap().components[0].kind,
            ComponentKind::Connector
        );
        let ground = r##"(kicad_sch
  (symbol (lib_id "Device:R") (at 100 100 0)
    (property "Reference" "R1") (property "Value" "1k")
    (pin "1" (at 95 100 0)) (pin "2" (at 105 100 0)))
  (symbol (lib_id "power:GND") (at 105 100 0)
    (property "Reference" "#PWR01") (property "Value" "GND")
    (pin "1" (at 105 100 0)))
  (label "GND" (at 105 100 0)))"##;
        let project = parse_kicad_sch(ground).unwrap();
        assert_eq!(project.components[0].nets[1], "0");
        assert_eq!(project.components[1].nets[0], "0");

        let aliases = r##"(kicad_sch
  (symbol (lib_id "power:VSS") (at 10 20 0)
    (property "Reference" "#PWR01") (property "Value" "VSS")
    (pin "1" (at 10 20 0)))
  (symbol (lib_id "power:GND") (at 10 20 0)
    (property "Reference" "#PWR02") (property "Value" "GND")
    (pin "1" (at 10 20 0))))"##;
        let project = parse_kicad_sch(aliases).unwrap();
        assert!(
            project
                .components
                .iter()
                .all(|component| component.nets.len() == 1 && component.nets[0] == "0")
        );
    }

    #[test]
    fn unsupported_hierarchy_and_bus_connectivity_are_reported() {
        let source = r#"(kicad_sch
  (symbol (lib_id "Device:R") (at 100 100 0)
    (property "Reference" "R1") (property "Value" "1k")
    (pin "1" (at 95 100 0)) (pin "2" (at 105 100 0)))
  (sheet (property "Sheetfile" "child.kicad_sch"))
  (bus (pts (xy 105 100) (xy 120 100))))"#;
        let project = parse_kicad_sch(source).unwrap();
        assert!(
            project
                .import_diagnostics
                .iter()
                .any(|diagnostic| diagnostic.contains("child.kicad_sch"))
        );
        assert!(
            project
                .import_diagnostics
                .iter()
                .any(|diagnostic| diagnostic.contains("bus segment"))
        );
        // A bus entry is bus connectivity too: a schematic that only draws
        // entries is a bus design, and it must not import as a plain wire net.
        let base = source.replace("(bus (pts (xy 105 100) (xy 120 100))", "(text \"note\"");
        assert!(
            !parse_kicad_sch(&base)
                .unwrap()
                .import_diagnostics
                .iter()
                .any(|diagnostic| diagnostic.contains("bus entry")),
            "free text is not bus connectivity"
        );
        let entry = format!(
            "{}  (bus_entry (at 120 100) (size 2.54 2.54) (stroke (width 0) (type default)))\n)",
            base.strip_suffix(')').expect("root close")
        );
        assert!(
            parse_kicad_sch(&entry)
                .unwrap()
                .import_diagnostics
                .iter()
                .any(|diagnostic| diagnostic.contains("bus entry"))
        );
    }

    /// A symbol that `(extends ...)` another one carries only its *extra* pins;
    /// the inherited ones live in the parent definition. KiCad 6/7 still write
    /// the inherited pin's coordinates on the placed instance, so that
    /// coordinate must be honoured instead of dropping the pin.
    #[test]
    fn placed_pins_survive_an_incomplete_library_definition() {
        let source = r##"(kicad_sch (version 20230121) (generator kicad_sch)
  (lib_symbols
    (symbol "MCU:Base" (symbol "Base_1_1"
      (pin input line (at 0 0 0) (length 2.54) (name "VDD") (number "1"))))
    (symbol "MCU:Child" (extends "MCU:Base") (symbol "Child_1_1"
      (pin input line (at 5.08 0 0) (length 2.54) (name "PA0") (number "5"))))
    (symbol "power:GND" (symbol "GND_1_1" (pin power_in line (at 0 0 90) (length 0) (number "1")))))
  (symbol (lib_id "MCU:Child") (at 100 100 0)
    (property "Reference" "U1") (property "Value" "MCU")
    (pin "1" (at 100 100 0)) (pin "5" (at 105.08 100 0)))
  (symbol (lib_id "power:GND") (at 100 100 0)
    (property "Reference" "#PWR01") (property "Value" "GND")
    (pin "1" (at 100 100 0)))
)"##;
        let project = parse_kicad_sch(source).unwrap();
        let u1 = project.components.iter().find(|c| c.id == "U1").unwrap();
        assert_eq!(
            u1.pin_pts,
            vec![[100.0, 100.0], [105.08, 100.0]],
            "the inherited pin must keep its placed coordinate"
        );
        assert_eq!(
            u1.pin_labels,
            vec!["1", "5:PA0"],
            "the inherited pin has no name in the child definition"
        );
        // Pin 1 sits on the ground marker, pin 5 is on a net of its own.
        assert_eq!(u1.nets[0], "0");
        assert_ne!(u1.nets[1], "0");
    }

    /// `duplicate_pin_numbers_are_jumpers` symbols (solder jumpers, net-tie
    /// pads) repeat a pin number. Resolving every occurrence to the *first*
    /// library pin collapsed them onto one point and shorted the part.
    #[test]
    fn repeated_pin_numbers_keep_their_own_geometry() {
        let source = r##"(kicad_sch (version 20260306) (generator "eeschema")
  (lib_symbols
    (symbol "Device:Jumper" (duplicate_pin_numbers_are_jumpers yes) (symbol "Jumper_1_1"
      (pin passive line (at -5.08 0 0) (length 2.54) (name "A") (number "1"))
      (pin passive line (at 0 -5.08 90) (length 2.54) (name "B") (number "1"))))
    (symbol "power:GND" (symbol "GND_1_1" (pin power_in line (at 0 0 90) (length 0) (number "1")))))
  (symbol (lib_id "Device:Jumper") (at 100 100 0)
    (property "Reference" "JP1") (property "Value" "Jumper")
    (pin "1" (uuid aaa)) (pin "1" (uuid bbb)))
  (symbol (lib_id "power:GND") (at 94.92 100 0)
    (property "Reference" "#PWR01") (property "Value" "GND")
    (pin "1" (uuid e)))
)"##;
        let project = parse_kicad_sch(source).unwrap();
        let jp1 = project.components.iter().find(|c| c.id == "JP1").unwrap();
        assert_eq!(
            jp1.pin_pts,
            vec![[94.92, 100.0], [100.0, 105.08]],
            "both pads must keep their own position"
        );
        assert_eq!(jp1.pin_labels, vec!["1:A", "1:B"]);
        assert_eq!(jp1.nets[0], "0", "pad A is wired to ground");
        assert_ne!(jp1.nets[1], "0", "pad B must not be shorted onto pad A");
    }

    #[test]
    fn duplicate_references_get_unique_ids_and_a_diagnostic() {
        let source = r##"(kicad_sch
  (symbol (lib_id "Device:R") (at 100 100 0) (unit 1)
    (property "Reference" "R1") (property "Value" "1k")
    (pin "1" (at 95 100 0)) (pin "2" (at 105 100 0)))
  (symbol (lib_id "Device:R") (at 200 100 0) (unit 1)
    (property "Reference" "R1") (property "Value" "2k")
    (pin "1" (at 195 100 0)) (pin "2" (at 205 100 0)))
)"##;
        let project = parse_kicad_sch(source).unwrap();
        let ids: Vec<&str> = project.components.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, vec!["R1A", "R1A_2"], "ids {ids:?}");
        assert!(
            project
                .import_diagnostics
                .iter()
                .any(|diagnostic| diagnostic.contains("duplicate reference")
                    && diagnostic.contains("R1A_2")),
            "{:?}",
            project.import_diagnostics
        );
    }

    /// A hidden pin *is* placed from `lib_symbols`, so the old "it is not
    /// connected" wording was false; and a hidden supply pin that ends up alone
    /// on its net is the one case a reader cannot see, so it is called out.
    #[test]
    fn hidden_pins_report_what_actually_happened() {
        let source = r##"(kicad_sch (version 20260306) (generator "eeschema")
  (lib_symbols
    (symbol "OpAmp:TL072" (symbol "TL072_1_1"
      (pin input line (at -5 2 0) (length 2.54) (name "+") (number "3"))
      (pin power_in line (at 0 -7 90) (length 2.54) hide (name "V+") (number "4"))))
    (symbol "power:GND" (symbol "GND_1_1" (pin power_in line (at 0 0 90) (length 0) (number "1")))))
  (symbol (lib_id "OpAmp:TL072") (at 100 100 0) (unit 1)
    (property "Reference" "U1") (property "Value" "TL072")
    (pin "3" (uuid a)) (pin "4" (uuid d)))
  (symbol (lib_id "power:GND") (at 100 107 0)
    (property "Reference" "#PWR01") (property "Value" "GND")
    (pin "1" (uuid e)))
  (wire (pts (xy 100 107) (xy 100 130)))
)"##;
        let project = parse_kicad_sch(source).unwrap();
        let u1 = project.components.iter().find(|c| c.id == "U1").unwrap();
        assert_eq!(u1.nets[1], "0", "the hidden supply pin is wired to ground");
        let wired: Vec<&String> = project
            .import_diagnostics
            .iter()
            .filter(|d| d.contains("hidden power_in pin 4"))
            .collect();
        assert_eq!(wired.len(), 1, "{:?}", project.import_diagnostics);
        assert!(
            wired[0].contains("invisible on the sheet") && wired[0].contains("verify"),
            "{}",
            wired[0]
        );
        assert!(
            !wired[0].contains("is not connected"),
            "the pin is placed, so it must not be reported as unconnected: {}",
            wired[0]
        );

        // Same symbol, but the hidden supply pin ends up alone on its net.
        let open = source
            .replace("(wire (pts (xy 100 107) (xy 100 130)))", "")
            .replace("(at 100 107 0)", "(at 100 130 0)");
        let project = parse_kicad_sch(&open).unwrap();
        assert!(
            project
                .import_diagnostics
                .iter()
                .any(|d| d.contains("hidden pin 4") && d.contains("only pin on net")),
            "{:?}",
            project.import_diagnostics
        );
    }

    /// A diode symbol without A/K pin names used to be wired pin1 -> pin2, but
    /// KiCad's own library numbers the cathode `1` (`Device:LED`, `Diode:BAV99`
    /// both have `1 = K`), so the guess produced a reversed diode — silently.
    #[test]
    fn an_unnamed_diode_symbol_follows_the_kicad_pin_convention() {
        let names: Vec<String> = ["1", "2"].iter().map(|n| (*n).to_string()).collect();
        let (kind, order, diagnostic) =
            classify_pins("Device:D_Schottky", "D1", "1N5817", None, &names);
        assert_eq!(kind, ComponentKind::Diode);
        assert_eq!(
            order,
            vec![1, 0],
            "pin 1 is the cathode in the KiCAD library"
        );
        assert!(
            diagnostic.unwrap().contains("no A/K pin names"),
            "a positional guess must be reported"
        );
        // With names present the order comes from them and stays silent.
        let named: Vec<String> = ["K", "A"].iter().map(|n| (*n).to_string()).collect();
        let (_, order, diagnostic) = classify_pins("Device:D", "D1", "1N4148", None, &named);
        assert_eq!(order, vec![1, 0]);
        assert!(diagnostic.is_none());
    }

    /// A two-pin part whose library id says nothing (a varistor, a custom
    /// two-terminal part) used to be modeled from the reference letter alone,
    /// with nothing said. The model is still chosen, but the guess is reported.
    #[test]
    fn a_reference_letter_only_guess_is_reported() {
        let names: Vec<String> = ["1", "2"].iter().map(|n| (*n).to_string()).collect();
        let (kind, order, diagnostic) = classify_pins("Custom:Varistor", "R5", "14V", None, &names);
        assert_eq!(kind, ComponentKind::Resistor);
        assert_eq!(order, vec![0, 1]);
        assert!(
            diagnostic.unwrap().contains("reference prefix 'R5'"),
            "a guess made from the reference letter alone must be said out loud"
        );
        // A standard library symbol is recognised by its id and stays silent.
        let (_, _, diagnostic) = classify_pins("Device:R", "R1", "1k", None, &names);
        assert!(diagnostic.is_none());
        // An unknown reference letter is still an unsupported part.
        let (kind, _, diagnostic) = classify_pins("Custom:Thing", "X1", "?", None, &names);
        assert_eq!(kind, ComponentKind::Connector);
        assert!(diagnostic.is_some());
    }

    /// A UTF-8 BOM is invisible to a reader and used by Windows editors; it must
    /// not turn a valid sheet into "expected kicad_sch root".
    #[test]
    fn a_utf8_byte_order_mark_is_tolerated() {
        let plain = r##"(kicad_sch (version 20260306)
  (symbol (lib_id "Device:R") (at 100 100 0)
    (property "Reference" "R1") (property "Value" "1k")
    (pin "1" (at 95 100 0)) (pin "2" (at 105 100 0))))"##;
        let project = parse_kicad_sch(&format!("\u{feff}{plain}")).unwrap();
        assert_eq!(project.components[0].id, "R1");
        let pcb = crate::pcb::parse_kicad_pcb(&format!(
            "\u{feff}(kicad_pcb (version 20240108) (net 0 \"\") (net 1 \"GND\")\
             (footprint \"R\" (layer \"F.Cu\") (at 0 0) (property \"Reference\" \"R1\")\
             (property \"Value\" \"1k\") (pad \"1\" smd roundrect (at 0 0) (net 1 \"GND\"))))"
        ))
        .unwrap();
        assert_eq!(pcb.footprints[0].reference, "R1");
    }
}

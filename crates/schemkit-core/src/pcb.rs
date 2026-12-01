//! Minimal KiCAD `.kicad_pcb` reader plus a schematic ↔ board parity check.
//!
//! The board is reduced to what a sync check needs: each footprint's reference,
//! value and the net of every pad. Comparing that against the imported
//! schematic immediately shows parts that were added/removed on one side,
//! value edits that were not pushed through, and nets whose pin/pad membership
//! drifted apart.

use crate::kicad::{Sexpr, child, parse_sexprs};
use crate::unit::parse_value;

#[derive(Debug, Clone)]
pub struct Footprint {
    pub reference: String,
    pub value: String,
    /// Footprint library id, e.g. `MountingHole:MountingHole_2.7mm_M2.5`.
    /// It is what tells a mechanical item from a part that belongs to the
    /// schematic, and it is what the schematic's `Footprint` property is
    /// compared against.
    pub library: String,
    /// Every token of the footprint's `(attr …)` line, verbatim.
    pub attrs: Vec<String>,
    /// Placement `(x, y)` from `(at …)`. A footprint with no `Reference`
    /// property can only be named by where it stands and what it is.
    pub at: (f64, f64),
    /// Copper side, e.g. `F.Cu` / `B.Cu`. Two footprints sharing one reference
    /// are only distinguishable by their package and their side.
    pub layer: String,
    /// Number of *every* pad, including pads that carry no net. An unconnected
    /// pad still exists on the board, so its number is what separates "the pin
    /// is open on both sides" from "the board has no such pad".
    pub pad_numbers: Vec<String>,
    /// `(pad number, net name)` for every pad that carries a net.
    pub pads: Vec<(String, String)>,
}

/// `(attr …)` tokens that mean "this footprint takes no part in the schematic
/// comparison as a part". The remaining tokens describe *how* a part is built,
/// not whether it has a schematic, so they never suppress anything:
/// `smd`, `through_hole`, `virtual`, `dnp`, `allow_missing_courtyard`,
/// `allow_soldermask_bridges`.
const NON_SCHEMATIC_ATTRS: [&str; 3] = ["board_only", "exclude_from_pos_files", "exclude_from_bom"];

impl Footprint {
    /// KiCAD marks this footprint as board furniture rather than a schematic
    /// part, so it must not be reported as missing from the schematic.
    pub fn is_mechanical(&self) -> bool {
        self.attrs
            .iter()
            .any(|a| NON_SCHEMATIC_ATTRS.contains(&a.as_str()))
    }
}

/// Every token of a `(attr …)` line.
fn attrs_of(node: &Sexpr) -> Vec<String> {
    node.as_list()
        .map(|items| {
            items
                .iter()
                .filter(|c| c.head() == Some("attr"))
                .filter_map(|c| c.as_list())
                .flat_map(|l| {
                    l.iter()
                        .skip(1)
                        .filter_map(|x| x.as_atom())
                        .map(String::from)
                })
                .collect()
        })
        .unwrap_or_default()
}

#[derive(Debug, Clone, Default)]
pub struct Pcb {
    pub footprints: Vec<Footprint>,
    pub nets: Vec<String>,
    /// Board constructs that carry connectivity or geometry this reader does not
    /// model, as `(what, count)`: `("copper zone", 1)`, `("via", 3)`, …
    ///
    /// 03-B2. They used to be dropped without a word, which made a board whose
    /// connectivity rides on a poured zone indistinguishable from one without
    /// it — and a via is exactly the kind of thing that makes a net real on the
    /// board and absent from any pad list. They change nothing in the
    /// comparison (pads and nets still decide that), so they are reported, not
    /// treated as differences.
    pub unmodelled: Vec<(String, usize)>,
}

impl Pcb {
    /// The unmodelled constructs as report lines, or nothing when the board
    /// holds only what the reader models.
    pub fn unmodelled_summary(&self) -> Vec<String> {
        self.unmodelled
            .iter()
            .map(|(what, count)| format!("{what} ({count})"))
            .collect()
    }
}

fn text_of(node: &Sexpr, key: &str) -> Option<String> {
    // KiCAD 7+: (property "Value" "10k"); older boards: (fp_text value "10k").
    if let Some(list) = node.as_list() {
        for c in list {
            let Some(items) = c.as_list() else { continue };
            let head = items.first().and_then(|x| x.as_atom()).unwrap_or("");
            match head {
                "property" => {
                    let k = items.get(1).and_then(|x| x.as_atom()).unwrap_or("");
                    if k.eq_ignore_ascii_case(key) {
                        if let Some(v) = items.get(2).and_then(|x| x.as_atom()) {
                            return Some(v.to_string());
                        }
                    }
                }
                "fp_text" => {
                    let k = items.get(1).and_then(|x| x.as_atom()).unwrap_or("");
                    if k.eq_ignore_ascii_case(key) {
                        if let Some(v) = items.get(2).and_then(|x| x.as_atom()) {
                            return Some(v.to_string());
                        }
                    }
                }
                _ => {}
            }
        }
    }
    None
}

/// `(at 10 20)` -> `(10.0, 20.0)`.
fn list_xy(node: &Sexpr) -> Option<(f64, f64)> {
    let l = node.as_list()?;
    Some((
        l.get(1)?.as_atom()?.parse().ok()?,
        l.get(2)?.as_atom()?.parse().ok()?,
    ))
}

/// Parse a `.kicad_pcb` into footprints + the board net list.
pub fn parse_kicad_pcb(text: &str) -> Result<Pcb, String> {
    let top = parse_sexprs(text).map_err(|e| format!("pcb parse: {e}"))?;
    let [root] = top.as_slice() else {
        return Err("expected one kicad_pcb root".into());
    };
    if root.head() != Some("kicad_pcb") {
        return Err("expected kicad_pcb root".into());
    }
    let items = root.as_list().ok_or("pcb root is not a list")?;

    let mut pcb = Pcb::default();
    // 03-B2: count the constructs the reader walks past. Only the heads that can
    // change what the comparison means are counted; `(embedded_fonts …)`,
    // `(general …)`, `(paper …)` and friends are metadata, not connectivity.
    let mut unmodelled: std::collections::BTreeMap<&'static str, usize> = Default::default();
    for c in items {
        match c.head() {
            Some("net") => {
                if let Some(l) = c.as_list() {
                    if let Some(name) = l.get(2).and_then(|x| x.as_atom()) {
                        pcb.nets.push(name.to_string());
                    }
                }
            }
            Some("footprint") => {
                let reference = text_of(c, "Reference").unwrap_or_default();
                let value = text_of(c, "Value").unwrap_or_default();
                // `(footprint "Lib:Name" …)` — the library id is the only thing
                // that says a footprint is a mounting hole rather than a part
                // whose schematic is missing.
                let library = c
                    .as_list()
                    .and_then(|l| l.get(1))
                    .and_then(|x| x.as_atom())
                    .unwrap_or("")
                    .to_string();
                let attrs = attrs_of(c);
                let layer = c
                    .as_list()
                    .and_then(|l| l.iter().find(|x| x.head() == Some("layer")))
                    .and_then(|n| n.as_list()?.get(1))
                    .and_then(|x| x.as_atom())
                    .unwrap_or("")
                    .to_string();
                let at = c
                    .as_list()
                    .and_then(|l| l.iter().find(|x| x.head() == Some("at")))
                    .and_then(list_xy)
                    .unwrap_or((0.0, 0.0));
                let mut pad_numbers = Vec::new();
                let mut pads = Vec::new();
                if let Some(l) = c.as_list() {
                    for p in l {
                        if p.head() != Some("pad") {
                            continue;
                        }
                        let Some(pl) = p.as_list() else { continue };
                        let number = pl
                            .get(1)
                            .and_then(|x| x.as_atom())
                            .unwrap_or("")
                            .to_string();
                        pad_numbers.push(number.clone());
                        // `(net <code> "Name")` — older files may use `(net "Name")`,
                        // and a pad with no net at all carries no name. Code `0` is
                        // KiCAD's "unconnected" net, so it is not a membership either.
                        let net = pl.iter().find(|x| x.head() == Some("net")).and_then(|n| {
                            let nl = n.as_list()?;
                            match nl
                                .iter()
                                .skip(1)
                                .filter_map(|x| x.as_atom())
                                .collect::<Vec<_>>()
                                .split_last()
                            {
                                // `(net 0 "")` — KiCAD's unconnected net.
                                Some((name, _)) if name.is_empty() => None,
                                // `(net 7)` — a bare code with no name at all.
                                Some((code, [])) if code.parse::<f64>().is_ok() => None,
                                Some((name, _)) => Some(name.to_string()),
                                None => None,
                            }
                        });
                        if let Some(name) = net {
                            pads.push((number, name));
                        }
                    }
                }
                pcb.footprints.push(Footprint {
                    reference,
                    value,
                    library,
                    attrs,
                    at,
                    layer,
                    pad_numbers,
                    pads,
                });
            }
            // Counted, not modelled: a filled copper pour joins every pad it
            // touches, a track segment is copper, a via is a connection between
            // layers, `gr_line` is the board outline and `net_class` is a rule
            // set. None of them appears in the pad-to-net comparison, so a
            // design whose connectivity *is* the pour reads as if it had none.
            Some(
                head @ ("zone" | "filled_polygon" | "segment" | "via" | "gr_line" | "gr_poly"
                | "gr_arc" | "gr_circle" | "net_class" | "target" | "dimension"),
            ) => {
                *unmodelled.entry(unmodelled_label(head)).or_default() += 1;
            }
            _ => {}
        }
    }
    pcb.unmodelled = unmodelled
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect();
    if pcb.nets.is_empty() {
        // Some board versions do not repeat the net table: derive it from pads.
        let mut seen = std::collections::BTreeSet::new();
        for f in &pcb.footprints {
            for (_, n) in &f.pads {
                seen.insert(n.clone());
            }
        }
        pcb.nets = seen.into_iter().collect();
    }
    Ok(pcb)
}

/// The report wording for a board construct that carries no modelled meaning.
fn unmodelled_label(head: &str) -> &'static str {
    match head {
        "zone" => "copper zone",
        "filled_polygon" => "filled polygon",
        "segment" => "track segment",
        "via" => "via",
        "gr_line" => "graphic line",
        "gr_poly" => "graphic outline",
        "gr_arc" => "graphic arc",
        "gr_circle" => "graphic circle",
        "net_class" => "net class",
        "target" => "target",
        "dimension" => "dimension",
        _ => "unmodelled construct",
    }
}

/// One net whose membership differs between the two sides.
#[derive(Debug, Clone)]
pub struct NetDiff {
    pub net: String,
    /// `REF.pad` present in the schematic only.
    pub only_schematic: Vec<String>,
    /// `REF.pad` present on the board only.
    pub only_pcb: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct ParityReport {
    pub schematic_only: Vec<String>,
    pub pcb_only: Vec<String>,
    /// `(reference, schematic value, pcb value)`
    pub value_mismatch: Vec<(String, String, String)>,
    pub net_diff: Vec<NetDiff>,
    pub schematic_pins: usize,
    pub pcb_pads: usize,
    /// Auto-named nets on each side (compared by membership, not by name).
    pub unnamed_schematic: usize,
    pub unnamed_pcb: usize,
    /// Footprints that take no part in the comparison as parts, listed instead of
    /// being called differences. Each entry is `REF LIBRARY (attr: …)`, so a
    /// mounting hole can be told apart from a part that has no schematic.
    ///
    /// Only `(attr board_only …)` lands here: that is KiCAD saying the footprint
    /// has no schematic symbol. A footprint marked *only*
    /// `exclude_from_pos_files` / `exclude_from_bom` is an ordinary part that is
    /// hand-fitted or not to be assembled, and it **is** where its schematic
    /// part lives — excluding it from the comparison by reference swallowed a
    /// real value mismatch (schematic `1k`, board `47k`) behind `PARITY OK`.
    pub mechanical_skipped: Vec<String>,
    /// Two footprints carrying the same reference: `REF (N footprints: LIB on
    /// LAYER, …)`. The `base_ref` fallback used to make the second one match
    /// the first, so this never reached the report.
    pub duplicate_board_reference: Vec<String>,
    /// Physically placed footprints with no `Reference` property, named by
    /// library id and placement: `LIB at X,Y`. They cannot take part in a
    /// pin-by-pin comparison — nothing identifies them — but they must not be
    /// skipped either.
    pub unnamed_footprints: Vec<String>,
    /// `(reference, schematic Footprint property, board library id)` for a part
    /// the two sides place differently. Filled by [`parity_with_footprints`],
    /// which needs the schematic's `Footprint` property.
    pub footprint_mismatch: Vec<(String, String, String)>,
    /// `REF (the board has LIB, the schematic assigns no footprint)`: a part
    /// KiCAD would delete on "update PCB from schematic".
    pub footprint_unassigned: Vec<String>,
    /// Set when the schematic was only partially imported, so nothing in this
    /// report is a verification. Empty for a schematic read in full — which is
    /// why it is not a category but a statement: every other field stays a
    /// comparison, this one says there was nothing to compare.
    pub schematic_incomplete: String,
    /// Board constructs the reader does not model (copper zones, vias, track
    /// segments, graphics, net classes). They do not make the report dirty: the
    /// comparison is decided by pads and nets either way. They are listed so a
    /// board whose connectivity rides on a pour is not read as one that has
    /// none.
    pub board_unmodelled: Vec<String>,
}

impl ParityReport {
    pub fn is_clean(&self) -> bool {
        self.schematic_only.is_empty()
            && self.pcb_only.is_empty()
            && self.value_mismatch.is_empty()
            && self.net_diff.is_empty()
            && self.duplicate_board_reference.is_empty()
            && self.unnamed_footprints.is_empty()
            && self.footprint_mismatch.is_empty()
            && self.footprint_unassigned.is_empty()
            && self.schematic_incomplete.is_empty()
    }
}

/// Ground-ish net names, so the schematic's `0` matches the board's `GND`.
fn is_ground_name(n: &str) -> bool {
    matches!(
        n.trim_start_matches('/').to_ascii_uppercase().as_str(),
        "0" | "GND" | "AGND" | "DGND" | "GNDA" | "GNDD" | "VSS" | "EARTH" | "GROUND"
    )
}

/// Auto-generated net names differ between the two tools KiCAD
/// (`Net-(R1-Pad1)`) and SchemKit (`N12`), so they are matched by membership.
///
/// **The path is stripped first** (03-A12). A board writes its nets under the
/// root sheet: `/Net-(R1-Pad1)`, `/unconnected-(R1-Pad2)`. Measured over the 19
/// projects KiCAD ships, **503 of 675 board net names (75 %) carry that `/`**,
/// so testing the raw string put three quarters of all auto-named nets into the
/// *named* bucket, where they are compared by name against a schematic that
/// calls them `N12` — and never match, so a real difference there is invisible.
/// (No false positive either: among the 94 auto-named nets of the corpus, not
/// one has a `/` inside the name itself.)
pub fn is_auto_name(n: &str) -> bool {
    let name = norm_net(n);
    name.is_empty() || name.starts_with("Net-(") || name.starts_with("unconnected-(") || {
        let t = name.strip_prefix('N').unwrap_or("");
        !t.is_empty() && t.chars().all(|c| c.is_ascii_digit())
    }
}

/// `"/sub/mid"` -> `"mid"`.
fn norm_net(name: &str) -> String {
    name.split('/')
        .rev()
        .find(|part| !part.is_empty())
        .unwrap_or("")
        .to_string()
}

/// The sheet path of a net name, canonicalised: `/a//b/`, `a/b` and `/a/b` are
/// the same net, and an empty name is the root's.
///
/// Public because it is one of the two functions that decide whether a net is
/// matched by name or by membership, and until wave C neither it nor
/// [`is_auto_name`] had a single test — the mutants `"/"` → `"/x"` (R20) and
/// `|| n.starts_with("N")` (S07) both survived the whole suite (backlog-05
/// T-06).
pub fn canonical_net_path(name: &str) -> String {
    let path: Vec<_> = name.split('/').filter(|part| !part.is_empty()).collect();
    if path.is_empty() {
        "/".to_string()
    } else {
        format!("/{}", path.join("/"))
    }
}

fn root_sheet_equivalent(a: &str, b: &str) -> bool {
    let a: Vec<_> = a.split('/').filter(|part| !part.is_empty()).collect();
    let b: Vec<_> = b.split('/').filter(|part| !part.is_empty()).collect();
    let (short, long) = if a.len() <= b.len() {
        (&a, &b)
    } else {
        (&b, &a)
    };
    short == long || (short.len() == 1 && long.len() == 2 && short[0] == long[1])
}

/// `10k`, `10kΩ` and `10000` are the same value; non-numeric values (part
/// numbers, `TL072`) fall back to a trimmed comparison.
fn transliterate_value(v: &str) -> String {
    let mut text = v
        .replace("мк", "u")
        .replace("мК", "u")
        .replace("Ом", "Ω")
        .replace("ом", "Ω")
        .replace('М', "MEG");
    text = text
        .chars()
        .map(|c| match c {
            'к' | 'К' => 'K',
            'м' => 'u',
            'н' | 'Н' => 'N',
            'п' | 'П' => 'P',
            'О' | 'Ω' => 'Ω',
            'Ф' => 'F',
            'В' => 'V',
            'А' => 'A',
            'Г' => 'G',
            c => c,
        })
        .collect();
    text
}

fn norm_value(v: &str) -> String {
    if v.trim() == "~" {
        return String::new();
    }
    let mut text: String = transliterate_value(v.trim())
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    if text.matches(',').count() == 1 {
        let position = text.find(',').unwrap_or(0);
        if position > 0
            && text
                .as_bytes()
                .get(position - 1)
                .is_some_and(u8::is_ascii_digit)
            && text
                .as_bytes()
                .get(position + 1)
                .is_some_and(u8::is_ascii_digit)
        {
            text.replace_range(position..=position, ".");
        }
    }

    let mut candidates = vec![text.clone()];
    for unit in ["Ω", "F", "H", "V", "A", "W", "R"] {
        if let Some(core) = text.strip_suffix(unit) {
            candidates.push(core.to_string());
            if unit == "Ω" && core.ends_with('M') {
                candidates.push(format!("{}EG", &core[..core.len() - 1]));
            }
        }
    }
    for candidate in candidates {
        if let Ok(value) = parse_value(&candidate) {
            return format!("{value:.12e}");
        }
    }
    text.to_ascii_uppercase()
}

/// `U1A`/`U1B`/`U1C` are one physical package: the board has a single `U1`.
fn base_ref(r: &str) -> &str {
    // char-safe (references in non-Latin projects are still valid UTF-8)
    let mut it = r.chars().rev();
    let last = it.next();
    let prev = it.next();
    match (last, prev) {
        (Some(c), Some(p)) if c.is_ascii_uppercase() && p.is_ascii_digit() => {
            &r[..r.len() - c.len_utf8()]
        }
        _ => r,
    }
}

/// `parity` plus the footprint-assignment comparison (03-A7).
///
/// [`parity`] cannot do that part: it takes an imported `Project`, and
/// `ProjectComponent` does not keep the symbol's `Footprint` property — reading
/// it needs the sheet text (see [`schematic_footprints`]). Feeding the pairs it
/// returns in here is what turns "every package in the design was replaced"
/// from `PARITY OK` into one named difference per part.
pub fn parity_with_footprints(
    project: &crate::project::Project,
    pcb: &Pcb,
    schematic_footprints: &[(String, String)],
) -> ParityReport {
    let mut report = parity(project, pcb);
    let board: std::collections::BTreeMap<&str, &str> = pcb
        .footprints
        .iter()
        .filter(|f| !f.reference.is_empty() && !f.reference.starts_with('#'))
        .map(|f| (f.reference.as_str(), f.library.as_str()))
        .collect();
    for (reference, schematic) in schematic_footprints {
        let assigned = !schematic.trim().is_empty() && schematic.trim() != "~";
        match (assigned, board.get(reference.as_str()).copied()) {
            (true, Some(board_library)) => {
                if !footprint_ids_match(schematic.trim(), board_library) {
                    report.footprint_mismatch.push((
                        reference.clone(),
                        schematic.trim().to_string(),
                        board_library.to_string(),
                    ));
                }
            }
            (true, None) => {} // nothing on the board to compare against
            // The schematic never assigned a package, yet the board carries one:
            // "update PCB from schematic" deletes that footprint.
            (false, Some(board_library)) => report.footprint_unassigned.push(format!(
                "{reference} (the board has {board_library}, the schematic assigns no footprint)"
            )),
            (false, None) => {}
        }
    }
    report
}

/// `Lib:Name` must be the same library id on both sides. Case matters (KiCAD
/// library nicknames are case-sensitive), a trailing variant suffix does not:
/// boards in the wild carry `R_0402_HandSolder` against a schematic that says
/// `R_0402`.
fn footprint_ids_match(schematic: &str, board: &str) -> bool {
    schematic == board
        || schematic
            .rsplit_once(':')
            .map(|(_, name)| board.ends_with(name))
            .unwrap_or(false)
}

/// The `Footprint` property of every placed symbol in a `.kicad_sch`, as
/// `(reference, library id)`.
///
/// Only direct children of the sheet root are walked, which is what keeps
/// `lib_symbols` out: a library symbol carries `Reference "R"` and
/// `Footprint "~"`, and comparing those placeholders against the board would
/// bury the real differences. Multi-unit symbols (`U1A`/`U1B`) appear once per
/// unit and are folded onto their base reference; units that disagree on the
/// package come back as one entry with both ids, so the mismatch is visible
/// instead of silently resolved.
pub fn schematic_footprints(text: &str) -> Result<Vec<(String, String)>, String> {
    let top = parse_sexprs(text).map_err(|e| format!("schematic parse: {e}"))?;
    let [root] = top.as_slice() else {
        return Err("expected one kicad_sch root".into());
    };
    if root.head() != Some("kicad_sch") {
        return Err("expected kicad_sch root".into());
    }
    let items = root.as_list().ok_or("schematic root is not a list")?;
    let mut out: Vec<(String, Vec<String>)> = Vec::new();
    for c in items {
        if c.head() != Some("symbol") {
            continue;
        }
        let reference = text_of(c, "Reference").unwrap_or_default();
        if reference.is_empty() || reference.starts_with('#') {
            continue;
        }
        // `(on_board no)` is KiCAD saying this part is never placed, so there is
        // no package to expect on the board and none to call missing. Without
        // this a part the designer deliberately keeps off the board produces a
        // footprint mismatch, or — worse — an "unassigned" difference that asks
        // for the very assignment `on_board no` forbids (03-A13).
        if child(c, "on_board")
            .and_then(|n| n.as_list())
            .and_then(|v| v.get(1))
            .and_then(|x| x.as_atom())
            == Some("no")
        {
            continue;
        }
        let library = text_of(c, "Footprint").unwrap_or_default();
        let library = library.trim();
        let base = base_ref(&reference).to_string();
        match out.iter_mut().find(|(r, _)| *r == base) {
            Some((_, ids)) => {
                if !library.is_empty() && !ids.iter().any(|id| id == library) {
                    ids.push(library.to_string());
                }
            }
            None => out.push((
                base,
                if library.is_empty() {
                    Vec::new()
                } else {
                    vec![library.to_string()]
                },
            )),
        }
    }
    Ok(out
        .into_iter()
        .map(|(reference, ids)| (reference, ids.join("|")))
        .collect())
}

/// Compare an imported schematic with a board.
pub fn parity(project: &crate::project::Project, pcb: &Pcb) -> ParityReport {
    let mut report = ParityReport::default();

    // A schematic the importer could not read in full has nothing to compare,
    // and an empty comparison used to read as `PARITY OK` at exit 0 — a false
    // all-clear over a design nobody looked at. Decision 03-D1, variant C: the
    // import succeeds (four of the 19 KiCAD template projects are valid sheets
    // with no symbols at all) and the report says why it cannot conclude.
    if !project.is_complete() {
        report.schematic_incomplete = project
            .import_diagnostics
            .iter()
            .find(|d| d.contains("no symbols"))
            .cloned()
            .unwrap_or_else(|| {
                "the schematic was only partially imported; nothing here is verified".to_string()
            });
    }
    if !pcb.unmodelled.is_empty() {
        report.board_unmodelled = pcb.unmodelled_summary();
    }

    // --- mechanical footprints ------------------------------------------------
    // A footprint KiCAD marks `board_only` / `exclude_from_pos_files` /
    // `exclude_from_bom` is board furniture: it has no schematic counterpart by
    // design, so it takes no part in the comparison — on both sides, or a hole
    // with a schematic symbol would come back as a schematic-only difference.
    // They are listed, never dropped silently.
    // A mechanical marking says "this footprint is not a schematic part", and
    // KiCAD's own library means it: `MountingHole:*` and `Fiducial:*` carry
    // `exclude_from_pos_files exclude_from_bom` and nothing else. But the same
    // two markers are what a designer puts on a DNP or hand-fitted variant,
    // which *does* have a symbol and *is* where that part lives. The attribute
    // alone cannot tell them apart — the schematic can: if a component claims
    // this footprint's reference exactly, the footprint is that part's home and
    // has to be compared, or a real mismatch (schematic `1k`, board `47k`)
    // hides behind `PARITY OK` with exit 0. Unit letters stay out of it: `U1A`
    // next to a real `U1` is furniture that shares a base name, not that part.
    let sch_exact: std::collections::BTreeSet<&str> = project
        .components
        .iter()
        .filter(|c| !c.id.starts_with('#') && !c.synthetic)
        .map(|c| c.id.as_str())
        .collect();
    let mut mechanical: std::collections::BTreeSet<String> = Default::default();
    for f in &pcb.footprints {
        if !f.is_mechanical() || f.reference.starts_with('#') || f.reference.is_empty() {
            continue;
        }
        if sch_exact.contains(f.reference.as_str()) {
            continue;
        }
        // The exact reference only. Folding `U1A` down to `U1` here would excuse
        // the schematic's own `U1` from the comparison, and a real part with no
        // footprint would disappear behind board furniture named after it —
        // `PARITY OK`, exit 0, and nothing said about the missing part. Unit
        // letters are a matching detail of real footprints, not a licence to
        // drop a schematic component.
        mechanical.insert(f.reference.clone());
        let attrs = f.attrs.join(" ");
        report.mechanical_skipped.push(if f.library.is_empty() {
            format!("{} (attr: {attrs})", f.reference)
        } else {
            format!("{} {} (attr: {attrs})", f.reference, f.library)
        });
    }
    let is_mechanical = |id: &str| mechanical.contains(id);

    // --- footprints with no identity of their own -----------------------------
    // A footprint KiCAD itself never writes, but hand-edited boards and CAD
    // exports do: no `Reference` property at all. It cannot be matched against a
    // schematic component and its pads cannot be named (`REF.pin` would be
    // `.1`), so it takes no part in the comparison — but it is a part standing
    // on the board, and it used to pass in silence.
    for f in &pcb.footprints {
        if !f.reference.is_empty() || f.reference.starts_with('#') {
            continue;
        }
        let library = if f.library.is_empty() {
            "footprint with no library id".to_string()
        } else {
            f.library.clone()
        };
        report
            .unnamed_footprints
            .push(format!("{library} at {},{}", f.at.0, f.at.1));
    }

    // --- two footprints, one reference -----------------------------------------
    // The most common assembly mistake on a board, and invisible until now: the
    // second footprint matched the first through the `base_ref` fallback, so
    // `pcb-only` stayed empty and parity said everything matched. Exact
    // references only — `U1A` + `U1` is a multi-unit package, not a duplicate,
    // and folding them together is exactly how a duplicate hides.
    let mut by_reference: std::collections::BTreeMap<String, Vec<usize>> = Default::default();
    for (i, f) in pcb.footprints.iter().enumerate() {
        if f.reference.starts_with('#') || f.reference.is_empty() {
            continue;
        }
        by_reference.entry(f.reference.clone()).or_default().push(i);
    }
    for (reference, indices) in &by_reference {
        if indices.len() < 2 {
            continue;
        }
        let places: Vec<String> = indices
            .iter()
            .map(|i| {
                let f = &pcb.footprints[*i];
                let side = if f.layer.is_empty() {
                    String::new()
                } else {
                    format!(" on {}", f.layer)
                };
                format!("{}{side}", f.library)
            })
            .collect();
        report.duplicate_board_reference.push(format!(
            "{reference} ({} footprints: {})",
            indices.len(),
            places.join(", ")
        ));
    }

    // --- references and values ------------------------------------------------
    // Multi-unit parts (U1A/U1B/U1C) map onto the single board footprint U1.
    let sch: Vec<(&str, &str)> = project
        .components
        .iter()
        .filter(|c| !c.id.starts_with('#') && !c.synthetic && !is_mechanical(&c.id))
        .map(|c| (c.id.as_str(), c.value_text.as_str()))
        .collect();
    let mut used: Vec<bool> = vec![false; pcb.footprints.len()];
    let mut matched_units: std::collections::HashSet<String> = Default::default();
    for (r, v) in &sch {
        let idx = pcb
            .footprints
            .iter()
            .enumerate()
            .find(|(i, f)| !used[*i] && f.reference == *r)
            .or_else(|| {
                pcb.footprints
                    .iter()
                    .enumerate()
                    .find(|(_, f)| f.reference == base_ref(r))
            })
            .map(|(i, _)| i);
        match idx {
            Some(i) => {
                used[i] = true;
                let f = &pcb.footprints[i];
                if !matched_units.insert(f.reference.clone()) {
                    continue; // multi-unit: report the value once per package
                }
                if norm_value(&f.value) != norm_value(v) {
                    report
                        .value_mismatch
                        .push((r.to_string(), v.to_string(), f.value.clone()));
                }
            }
            None => report.schematic_only.push(r.to_string()),
        }
    }
    for (i, f) in pcb.footprints.iter().enumerate() {
        if f.reference.starts_with('#') || f.reference.is_empty() || f.is_mechanical() {
            continue;
        }
        let known = sch
            .iter()
            .any(|(r, _)| *r == f.reference || base_ref(r) == f.reference);
        if !known && !used[i] {
            report.pcb_only.push(f.reference.clone());
        }
    }

    // A `exclude_from_*` footprint is not a schematic part — it never becomes
    // "only on the board" — but when a schematic part *does* claim its
    // reference, that footprint is where the part physically is, so its pads
    // and its value have to be compared. Dropping it from the net side while
    // keeping the part on the schematic side would report every one of its nets
    // as "only in schematic".
    let in_net_comparison =
        |f: &Footprint| !f.is_mechanical() || sch_exact.contains(f.reference.as_str());

    // --- net membership -------------------------------------------------------
    // Collect per side: net name -> set of "REF.pin".
    let mut raw_sch: std::collections::BTreeMap<String, std::collections::BTreeSet<String>> =
        Default::default();
    for c in &project.components {
        if c.id.starts_with('#') || c.synthetic || is_mechanical(&c.id) {
            continue;
        }
        for (i, net) in c.nets.iter().enumerate() {
            if net.is_empty() {
                continue;
            }
            let label = c.pin_labels.get(i).cloned().unwrap_or_default();
            let pin = label.split(':').next().unwrap_or("").to_string();
            // Unit letters are a schematic-side detail: U1A/U1B/U1C are the
            // single board footprint U1.
            raw_sch
                .entry(net.clone())
                .or_default()
                .insert(format!("{}.{}", base_ref(&c.id), pin));
            report.schematic_pins += 1;
        }
    }
    let mut raw_pcb: std::collections::BTreeMap<String, std::collections::BTreeSet<String>> =
        Default::default();
    // Pad number per board reference, netless pads included: an unconnected pad
    // still exists, and "the pin is open on both sides" has to be told apart
    // from "the board has no such pad".
    let mut board_pads: std::collections::BTreeMap<&str, std::collections::BTreeSet<&str>> =
        Default::default();
    for f in &pcb.footprints {
        if f.reference.starts_with('#') || f.reference.is_empty() || !in_net_comparison(f) {
            continue;
        }
        board_pads
            .entry(f.reference.as_str())
            .or_default()
            .extend(f.pad_numbers.iter().map(|n| n.as_str()));
        for (pad, net) in &f.pads {
            if net.is_empty() {
                continue;
            }
            raw_pcb
                .entry(net.clone())
                .or_default()
                .insert(format!("{}.{}", f.reference, pad));
            report.pcb_pads += 1;
        }
    }

    // --- single-member nets (03-B1) -------------------------------------------
    // A net with one member says nothing about connectivity beyond that pin, so
    // the two tools cannot be asked to agree on its membership — KiCAD names it
    // after the pad (`unconnected-(R1-Pad2)`, `Net-(R1-Pad2)`) while SchemKit
    // used to invent `N12`, and the old `if m.len() > 1` filter dropped both
    // sides before anybody could compare them. What *is* comparable is the
    // state of the pin itself: open on both sides is agreement, and a pin the
    // schematic leaves on a net of its own while the board carries no pad for it
    // is the pad-never-fitted case that used to pass as `PARITY OK`.
    for (name, members) in &raw_sch {
        // Only the nets that are matched by membership reach here: a net with a
        // declared name is already compared by name, and reporting it twice
        // would double every difference that goes with it.
        if members.len() != 1 || !(is_ground_name(name) || is_auto_name(name)) {
            continue;
        }
        let pin = members.iter().next().expect("one member");
        let Some((reference, pad)) = pin.split_once('.') else {
            continue;
        };
        // The part itself has to be on the board: a part that is missing
        // altogether is `schematic_only`, and a footprint with no reference
        // cannot be attributed to any pin (it is reported as unnamed).
        let Some(pads) = board_pads.get(reference) else {
            continue;
        };
        if pads.contains(pad) {
            continue; // the pad is on the board: open there too, or on a real net
        }
        report.net_diff.push(NetDiff {
            net: format!("{name} (no pad on the board)"),
            only_schematic: vec![pin.clone()],
            only_pcb: Vec::new(),
        });
    }
    // Named, non-ground nets are matched by (normalised) name; ground-like and
    // auto-named nets are matched by **membership**, because the two tools name
    // those differently (`0` vs `GNDA`/`GNDD`, `N12` vs `Net-(R1-Pad1)`).
    let mut named_sch: std::collections::BTreeMap<String, std::collections::BTreeSet<String>> =
        Default::default();
    let mut paths_sch: std::collections::BTreeMap<String, std::collections::BTreeSet<String>> =
        Default::default();
    let mut sets_sch: Vec<(String, std::collections::BTreeSet<String>)> = Vec::new();
    for (n, m) in &raw_sch {
        if is_ground_name(n) || is_auto_name(n) {
            if m.len() > 1 {
                sets_sch.push((n.clone(), m.clone()));
            }
        } else {
            let path = canonical_net_path(n);
            paths_sch
                .entry(norm_net(n))
                .or_default()
                .insert(path.clone());
            named_sch.entry(path).or_default().extend(m.iter().cloned());
        }
    }
    let mut named_pcb: std::collections::BTreeMap<String, std::collections::BTreeSet<String>> =
        Default::default();
    let mut paths_pcb: std::collections::BTreeMap<String, std::collections::BTreeSet<String>> =
        Default::default();
    let mut sets_pcb: Vec<(String, std::collections::BTreeSet<String>)> = Vec::new();
    for (n, m) in &raw_pcb {
        if is_ground_name(n) || is_auto_name(n) {
            if m.len() > 1 {
                sets_pcb.push((n.clone(), m.clone()));
            }
        } else {
            let path = canonical_net_path(n);
            paths_pcb
                .entry(norm_net(n))
                .or_default()
                .insert(path.clone());
            named_pcb.entry(path).or_default().extend(m.iter().cloned());
        }
    }

    let mut path_keys: std::collections::BTreeSet<String> = paths_sch.keys().cloned().collect();
    path_keys.extend(paths_pcb.keys().cloned());
    let mut matched_paths: Vec<(String, String)> = Vec::new();
    for key in path_keys {
        let schematic_paths = paths_sch.get(&key).cloned().unwrap_or_default();
        let pcb_paths = paths_pcb.get(&key).cloned().unwrap_or_default();
        let mut used_pcb = std::collections::BTreeSet::new();
        let mut unmatched_schematic = Vec::new();
        let mut ambiguous = false;
        for schematic_path in &schematic_paths {
            let candidates: Vec<_> = pcb_paths
                .iter()
                .filter(|pcb_path| {
                    !used_pcb.contains(*pcb_path) && root_sheet_equivalent(schematic_path, pcb_path)
                })
                .cloned()
                .collect();
            match candidates.as_slice() {
                [pcb_path] => {
                    used_pcb.insert(pcb_path.clone());
                    matched_paths.push((schematic_path.clone(), pcb_path.clone()));
                }
                [] => unmatched_schematic.push(schematic_path.clone()),
                _ => ambiguous = true,
            }
        }
        let unmatched_pcb: Vec<_> = pcb_paths
            .iter()
            .filter(|path| !used_pcb.contains(*path))
            .cloned()
            .collect();
        if ambiguous {
            report.net_diff.push(NetDiff {
                net: format!("{key} (ambiguous sheet path)"),
                only_schematic: schematic_paths
                    .iter()
                    .map(|path| format!("net path {path}"))
                    .collect(),
                only_pcb: pcb_paths
                    .iter()
                    .map(|path| format!("net path {path}"))
                    .collect(),
            });
        }
        if !ambiguous && unmatched_schematic.len() == 1 && unmatched_pcb.len() == 1 {
            report.net_diff.push(NetDiff {
                net: format!("{key} (sheet path mismatch)"),
                only_schematic: vec![format!("net path {}", unmatched_schematic[0])],
                only_pcb: vec![format!("net path {}", unmatched_pcb[0])],
            });
        } else {
            for schematic_path in unmatched_schematic {
                report.net_diff.push(NetDiff {
                    net: key.clone(),
                    only_schematic: vec![format!("net path {schematic_path}")],
                    only_pcb: Vec::new(),
                });
            }
            for pcb_path in unmatched_pcb {
                report.net_diff.push(NetDiff {
                    net: key.clone(),
                    only_schematic: Vec::new(),
                    only_pcb: vec![format!("net path {pcb_path}")],
                });
            }
        }
    }

    for (schematic_path, pcb_path) in matched_paths {
        let a = named_sch.get(&schematic_path).cloned().unwrap_or_default();
        let b = named_pcb.get(&pcb_path).cloned().unwrap_or_default();
        let only_schematic: Vec<String> = a.difference(&b).cloned().collect();
        let only_pcb: Vec<String> = b.difference(&a).cloned().collect();
        if !only_schematic.is_empty() || !only_pcb.is_empty() {
            let net = if schematic_path == pcb_path {
                norm_net(&schematic_path)
            } else {
                format!(
                    "{} ({schematic_path} ↔ {pcb_path})",
                    norm_net(&schematic_path)
                )
            };
            report.net_diff.push(NetDiff {
                net,
                only_schematic,
                only_pcb,
            });
        }
    }

    // Ground / auto-named nets: identical names are compared directly (that
    // reads much better), the rest are matched by how much of their membership
    // they share. Demanding an *identical* member set turned a single lost pin
    // into "this net is missing" on both sides, with the pins that are actually
    // equal printed as part of the difference — and the real difference (one
    // pin) never appeared on its own.
    report.unnamed_schematic = sets_sch.len();
    report.unnamed_pcb = sets_pcb.len();
    let mut pool: Vec<(String, std::collections::BTreeSet<String>)> = Vec::new();
    let mut same_name: std::collections::BTreeMap<&str, &std::collections::BTreeSet<String>> =
        Default::default();
    for (label, m) in &sets_pcb {
        same_name.insert(label.as_str(), m);
    }
    for (label, m) in &sets_sch {
        match same_name.get(label.as_str()) {
            Some(pm) => {
                let only_schematic: Vec<String> = m.difference(pm).cloned().collect();
                let only_pcb: Vec<String> = pm.difference(m).cloned().collect();
                if !only_schematic.is_empty() || !only_pcb.is_empty() {
                    report.net_diff.push(NetDiff {
                        net: label.clone(),
                        only_schematic,
                        only_pcb,
                    });
                }
            }
            None => pool.push((label.clone(), m.clone())),
        }
    }
    let schematic_labels: std::collections::BTreeSet<&str> =
        sets_sch.iter().map(|(l, _)| l.as_str()).collect();
    let mut pool_pcb: Vec<(String, std::collections::BTreeSet<String>)> = sets_pcb
        .into_iter()
        .filter(|(l, _)| !schematic_labels.contains(l.as_str()))
        .collect();

    // 1. identical membership — the two tools renamed nothing, so these agree.
    pool.retain(|(_, m)| match pool_pcb.iter().position(|(_, pm)| pm == m) {
        Some(pos) => {
            pool_pcb.remove(pos);
            false
        }
        None => true,
    });

    // 2. best overlap: two nets that share at least half their pins are the same
    // net under two different names. Best first, so a pin that fits one
    // candidate well is not stolen by a worse one.
    let mut candidates: Vec<(f64, usize, usize)> = Vec::new();
    for (i, (_, a)) in pool.iter().enumerate() {
        for (j, (_, b)) in pool_pcb.iter().enumerate() {
            let shared = a.intersection(b).count();
            let union = a.union(b).count();
            if shared * 2 < union {
                continue;
            }
            candidates.push((shared as f64 / union as f64, i, j));
        }
    }
    candidates.sort_by(|x, y| {
        y.0.partial_cmp(&x.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| pool[x.1].0.cmp(&pool[y.1].0))
            .then_with(|| pool_pcb[x.2].0.cmp(&pool_pcb[y.2].0))
    });
    let mut paired_sch: std::collections::BTreeSet<usize> = Default::default();
    let mut paired_pcb: std::collections::BTreeSet<usize> = Default::default();
    for (_, i, j) in candidates {
        if !paired_sch.insert(i) || !paired_pcb.insert(j) {
            continue;
        }
        let (label, m) = &pool[i];
        let (pcb_label, pm) = &pool_pcb[j];
        let only_schematic: Vec<String> = m.difference(pm).cloned().collect();
        let only_pcb: Vec<String> = pm.difference(m).cloned().collect();
        if !only_schematic.is_empty() || !only_pcb.is_empty() {
            report.net_diff.push(NetDiff {
                net: format!("{label} ↔ {pcb_label} (ground/unnamed net)"),
                only_schematic,
                only_pcb,
            });
        }
    }

    // 3. whatever is left shares nothing with the other side: the whole
    // membership is the difference, as before.
    for (i, (label, m)) in pool.iter().enumerate() {
        if !paired_sch.contains(&i) {
            report.net_diff.push(NetDiff {
                net: format!("{label} (ground/unnamed net)"),
                only_schematic: m.iter().cloned().collect(),
                only_pcb: Vec::new(),
            });
        }
    }
    for (j, (label, m)) in pool_pcb.iter().enumerate() {
        if !paired_pcb.contains(&j) {
            report.net_diff.push(NetDiff {
                net: format!("{label} (ground/unnamed net)"),
                only_schematic: Vec::new(),
                only_pcb: m.iter().cloned().collect(),
            });
        }
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    const PCB: &str = r#"
(kicad_pcb (version 20240108) (generator pcbnew)
  (net 0 "")
  (net 1 "/in")
  (net 2 "/mid")
  (net 3 "/out")
  (footprint "Resistor_SMD:R_0402" (layer "F.Cu") (at 10 10)
    (property "Reference" "R1") (property "Value" "1k")
    (pad "1" smd roundrect (at -0.5 0) (net 1 "/in"))
    (pad "2" smd roundrect (at 0.5 0) (net 2 "/mid")))
  (footprint "Capacitor_SMD:C_0402" (layer "F.Cu") (at 20 10)
    (property "Reference" "C1") (property "Value" "10u")
    (pad "1" smd roundrect (at -0.5 0) (net 2 "/mid"))
    (pad "2" smd roundrect (at 0.5 0) (net 3 "/out")))
  (footprint "TestPoint:TP" (layer "F.Cu") (at 30 10)
    (property "Reference" "TP1") (property "Value" "TP")
    (pad "1" smd circle (at 0 0)))
)
"#;

    const SCH: &str = r#"(kicad_sch (version 20230121) (generator kicad_sch)
  (symbol (lib_id "Device:R") (at 100 100 0)
    (property "Reference" "R1") (property "Value" "1k")
    (pin "1" (at 95 100 180)) (pin "2" (at 105 100 0)))
  (symbol (lib_id "Device:C") (at 130 100 0)
    (property "Reference" "C1") (property "Value" "10u")
    (pin "1" (at 125 100 180)) (pin "2" (at 135 100 0)))
  (symbol (lib_id "Connector:TestPoint") (at 140 100 0)
    (property "Reference" "TP1") (property "Value" "TP")
    (pin "1" (at 140 100 0)))
  (wire (pts (xy 105 100) (xy 125 100)))
  (label "in" (at 95 100 0))
  (label "mid" (at 115 100 0))
  (label "out" (at 135 100 0))
)"#;

    fn both() -> (crate::project::Project, Pcb) {
        (
            crate::kicad::parse_kicad_sch(SCH).unwrap(),
            parse_kicad_pcb(PCB).unwrap(),
        )
    }

    #[test]
    fn pcb_parses_footprints_and_pads() {
        let pcb = parse_kicad_pcb(PCB).unwrap();
        assert_eq!(pcb.footprints.len(), 3);
        assert_eq!(pcb.footprints[0].reference, "R1");
        assert_eq!(pcb.footprints[0].value, "1k");
        assert_eq!(
            pcb.footprints[0].pads,
            vec![
                ("1".to_string(), "/in".to_string()),
                ("2".to_string(), "/mid".to_string())
            ]
        );
        assert!(pcb.nets.contains(&"/mid".to_string()));
        // A pad without a net is simply not part of any net.
        assert!(pcb.footprints[2].pads.is_empty());
    }

    #[test]
    fn clean_pair_has_no_differences() {
        let (sch, pcb) = both();
        let r = parity(&sch, &pcb);
        assert!(r.is_clean(), "{r:?}");
    }

    #[test]
    fn catches_value_and_net_drift() {
        let (sch, pcb) = both();
        let mut broken = pcb.clone();
        broken.footprints[0].value = "4k7".to_string();
        // move C1 pad 2 from /out to /mid
        broken.footprints[1].pads[1].1 = "/mid".to_string();
        let r = parity(&sch, &broken);
        assert_eq!(r.value_mismatch.len(), 1, "{r:?}");
        assert_eq!(r.value_mismatch[0].0, "R1");
        assert!(r.net_diff.iter().any(|d| d.net == "out"), "{r:?}");
    }

    #[test]
    fn pcb_rejects_wrong_root() {
        assert!(parse_kicad_pcb("hello").is_err());
        assert!(parse_kicad_pcb("(garbage (x 1))").is_err());
        assert!(parse_kicad_pcb("(kicad_pcb) (kicad_pcb)").is_err());
    }

    #[test]
    fn parity_reports_missing_value_on_either_side() {
        let (sch, pcb) = both();
        let mut board = pcb.clone();
        board.footprints[0].value.clear();
        let report = parity(&sch, &board);
        assert_eq!(
            report.value_mismatch,
            vec![("R1".into(), "1k".into(), String::new())]
        );

        let mut schematic = sch.clone();
        schematic.components[0].value_text.clear();
        let report = parity(&schematic, &pcb);
        assert_eq!(
            report.value_mismatch,
            vec![("R1".into(), String::new(), "1k".into())]
        );

        let mut placeholder = pcb;
        placeholder.footprints[0].value = "~".into();
        let mut unspecified = sch.clone();
        unspecified.components[0].value_text.clear();
        assert!(parity(&unspecified, &placeholder).is_clean());
    }

    #[test]
    fn parity_normalizes_cyrillic_engineering_units() {
        let (mut sch, pcb) = both();
        sch.components[0].value_text = "1кОм".into();
        assert!(parity(&sch, &pcb).is_clean());
        sch.components[0].value_text = "1 мкОм".into();
        let mut micro_ohm = pcb.clone();
        micro_ohm.footprints[0].value = "0.000001".into();
        assert!(parity(&sch, &micro_ohm).is_clean());
    }

    #[test]
    fn parity_accepts_matching_duplicate_sheet_paths() {
        let (mut sch, mut pcb) = both();
        sch.components[0].nets[1] = "/a/foo".into();
        sch.components[1].nets[0] = "/b/foo".into();
        pcb.footprints[0].pads[1].1 = "/a/foo".into();
        pcb.footprints[1].pads[0].1 = "/b/foo".into();
        assert!(parity(&sch, &pcb).is_clean());
    }

    #[test]
    fn parity_rejects_ambiguous_sheet_paths() {
        let (mut sch, mut pcb) = both();
        sch.components[0].nets[1] = "/foo".into();
        sch.components[1].nets[0] = "/b/foo".into();
        pcb.footprints[0].pads[1].1 = "/a/foo".into();
        pcb.footprints[1].pads[0].1 = "/c/foo".into();
        let report = parity(&sch, &pcb);
        assert!(
            report
                .net_diff
                .iter()
                .any(|d| d.net.contains("ambiguous sheet path")),
            "{report:?}"
        );
        sch.components[0].nets[1] = "/x/foo".into();
        sch.components[1].nets[0] = "/x/foo".into();
        pcb.footprints[0].pads[1].1 = "/y/foo".into();
        pcb.footprints[1].pads[0].1 = "/y/foo".into();
        let report = parity(&sch, &pcb);
        assert!(
            report
                .net_diff
                .iter()
                .any(|d| d.net.contains("sheet path mismatch")),
            "{report:?}"
        );
    }

    #[test]
    fn parity_does_not_treat_ground_suffixes_as_aliases() {
        let (mut sch, mut pcb) = both();
        sch.components[0].nets[1] = "0".into();
        sch.components[1].nets[0] = "0".into();
        pcb.footprints[0].pads[1].1 = "GND5V".into();
        pcb.footprints[1].pads[0].1 = "GND3V3".into();
        assert!(!parity(&sch, &pcb).is_clean());
    }

    #[test]
    fn catches_missing_parts() {
        let (sch, pcb) = both();
        let mut broken = pcb.clone();
        broken.footprints.retain(|f| f.reference != "C1");
        let r = parity(&sch, &broken);
        assert_eq!(r.schematic_only, vec!["C1".to_string()]);
        // ...and the parts only on the board are reported too.
        broken.footprints.push(Footprint {
            reference: "R99".into(),
            value: "1k".into(),
            library: "Resistor_SMD:R_0402".into(),
            attrs: Vec::new(),
            at: (0.0, 0.0),
            layer: "F.Cu".into(),
            pad_numbers: Vec::new(),
            pads: vec![],
        });
        let r = parity(&sch, &broken);
        assert_eq!(r.pcb_only, vec!["R99".to_string()]);
    }

    /// KiCAD's net code `0` is "unconnected", and a pad may carry a net node
    /// with no name at all. Neither is a net membership, and neither may be
    /// mistaken for one (a bare code used to be read as the net *name*, which
    /// silently invented a net called e.g. "7").
    #[test]
    fn a_pad_net_without_a_name_is_not_a_net() {
        let source = r#"
(kicad_pcb (version 20240108) (generator pcbnew)
  (net 0 "")
  (net 1 "/mid")
  (footprint "R_0402" (layer "F.Cu") (at 10 10)
    (property "Reference" "R1") (property "Value" "1k")
    (pad "1" smd roundrect (at 0 0) (net 1 "/mid"))
    (pad "2" smd roundrect (at 1 0) (net 0 ""))
    (pad "3" smd roundrect (at 2 0) (net 7))
    (pad "4" smd roundrect (at 3 0)))
)
"#;
        let pcb = parse_kicad_pcb(source).unwrap();
        assert_eq!(
            pcb.footprints[0].pads,
            vec![("1".to_string(), "/mid".to_string())],
            "only a named, non-zero net is a membership: {:?}",
            pcb.footprints[0].pads
        );
        assert!(!pcb.nets.iter().any(|n| n == "7"), "nets {:?}", pcb.nets);
    }
}

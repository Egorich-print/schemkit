//! Wave A regressions for the KiCAD importer (`kicad.rs`).
//!
//! * **WA-07** — KiCAD's *rescue* feature renames a power symbol
//!   `power:GND` to `<project>-rescue:GND-power`. The importer used to decide
//!   "this is a power symbol" from the `power:` namespace alone, so a rescued
//!   ground stopped being node `0` and a resistive divider silently came out
//!   physically wrong at exit 0. KiCAD marks the symbol with `(power)` inside
//!   `lib_symbols`, and that marker is namespace-independent.
//! * **WA-10** — a pin that is the only member of its net was handed a
//!   fabricated `N<n>` name with no diagnostic anywhere, so a dangling pad was
//!   invisible until the solver complained with a generic "singular" that names
//!   no pin. KiCAD names the same net `unconnected-(REF-PadN)`.
//!
//! Ground truth for every deck below is `kicad-cli 10.0.6 sch export netlist`;
//! the generated sheets are byte-for-byte the ones the oracle was run on.

use std::collections::BTreeMap;

use schemkit_core::kicad::parse_kicad_sch;
use schemkit_core::project::{ComponentKind, Project};
use schemkit_core::solver::solve_dc;

// ---------------------------------------------------------------------------
// A minimal KiCAD 10 sheet writer (only what these decks need).
// ---------------------------------------------------------------------------

const SHEET_UUID: &str = "e70b6168-f98e-4322-bc55-500948ef7b77";

fn q(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Deterministic UUID stand-in; kicad-cli only wants unique ids.
fn fnv(seed: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in seed.bytes() {
        h ^= u64::from(byte);
        h = h.wrapping_mul(0x1000_0000_01b3);
    }
    h
}

fn uid(seed: &str) -> String {
    format!("00000000-0000-0000-0000-{:012x}", fnv(seed))
}

fn pin_uuid(lib_id: &str, num: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in lib_id
        .bytes()
        .chain(std::iter::once(b'#'))
        .chain(num.bytes())
    {
        h ^= u64::from(byte);
        h = h.wrapping_mul(0x1000_0000_01b3);
    }
    format!(
        "{:08x}-{:04x}-4{:03x}-8{:03x}-{:012x}",
        h as u32,
        (h >> 32) as u16,
        (h >> 16) & 0xfff,
        (h >> 8) & 0xfff,
        h
    )
}

fn font() -> &'static str {
    "(effects (font (size 1.27 1.27)))"
}

fn font_hidden() -> &'static str {
    "(effects (font (size 1.27 1.27)) (hide yes))"
}

fn lib_pin(num: &str, name: &str, etype: &str, x: f64, y: f64, angle: f64, len: f64) -> String {
    format!(
        "\t\t\t\t(pin {etype} line (at {x} {y} {angle}) (length {len})\n\
         \t\t\t\t\t(name {} {})\n\t\t\t\t\t(number {} {})\n\t\t\t\t)\n",
        q(name),
        font(),
        q(num),
        font()
    )
}

fn lib_head(name: &str, reference: &str, value: &str, description: &str) -> String {
    format!(
        "\t(symbol {}\n\t\t(pin_names (offset 0))\n\
         \t\t(exclude_from_sim no)\n\t\t(in_bom yes)\n\t\t(on_board yes)\n\t\t(in_pos_files yes)\n\
         \t\t(property \"Reference\" {} (at 2.032 0 90) {})\n\
         \t\t(property \"Value\" {} (at 0 0 90) {})\n\
         \t\t(property \"Footprint\" \"\" (at -1.778 0 90) {})\n\
         \t\t(property \"Datasheet\" \"~\" (at 0 0 0) {})\n\
         \t\t(property \"Description\" {} (at 0 0 0) {})\n",
        q(name),
        q(reference),
        font(),
        q(value),
        font(),
        font_hidden(),
        font_hidden(),
        q(description),
        font_hidden(),
    )
}

fn lib_symbol_r() -> String {
    format!(
        "{}\t\t(symbol \"R_0_1\"\n\
         \t\t\t(rectangle (start -1.016 2.54) (end 1.016 -2.54)\n\
         \t\t\t\t(stroke (width 0.254) (type default))\n\t\t\t\t(fill (type none))\n\t\t\t)\n\t\t)\n\
         \t\t(symbol \"R_1_1\"\n{}{}\t\t)\n\t\t(embedded_fonts no)\n\t)\n",
        lib_head("Device:R", "R", "R", "Resistor"),
        lib_pin("1", "", "passive", 0.0, 3.81, 270.0, 1.27),
        lib_pin("2", "", "passive", 0.0, -3.81, 90.0, 1.27),
    )
}

fn lib_symbol_c() -> String {
    format!(
        "{}\t\t(symbol \"C_0_1\"\n\
         \t\t\t(polyline (pts (xy -2.032 -0.762) (xy 2.032 -0.762))\n\
         \t\t\t\t(stroke (width 0.508) (type default)) (fill (type none))\n\t\t\t)\n\
         \t\t\t(polyline (pts (xy -2.032 0.762) (xy 2.032 0.762))\n\
         \t\t\t\t(stroke (width 0.508) (type default)) (fill (type none))\n\t\t\t)\n\t\t)\n\
         \t\t(symbol \"C_1_1\"\n{}{}\t\t)\n\t\t(embedded_fonts no)\n\t)\n",
        lib_head("Device:C", "C", "C", "Unpolarized capacitor"),
        lib_pin("1", "", "passive", 0.0, 3.81, 270.0, 1.27),
        lib_pin("2", "", "passive", 0.0, -3.81, 90.0, 1.27),
    )
}

fn lib_symbol_v() -> String {
    format!(
        "{}\t\t(symbol \"V_0_1\"\n\
         \t\t\t(circle (center 0 0) (radius 2.54)\n\
         \t\t\t\t(stroke (width 0.254) (type default)) (fill (type none))\n\t\t\t)\n\t\t)\n\
         \t\t(symbol \"V_1_1\"\n{}{}\t\t)\n\t\t(embedded_fonts no)\n\t)\n",
        lib_head("Device:V", "V", "V", "Voltage source"),
        lib_pin("1", "+", "passive", 0.0, 3.81, 270.0, 0.0),
        lib_pin("2", "-", "passive", 0.0, -3.81, 90.0, 0.0),
    )
}

/// A diode. The KiCAD 10 library names its pins `K` and `A`, and KiCAD puts
/// that pin name into the net name of a net that holds only this pad
/// (`unconnected-(D1-A-Pad1)`).
fn lib_symbol_d() -> String {
    format!(
        "{}\t\t(symbol \"D_0_1\"\n\
         \t\t\t(polyline\n\t\t\t\t(pts (xy -1.27 1.27) (xy -1.27 -1.27))\n\
         \t\t\t\t(stroke (width 0.254) (type default)) (fill (type none))\n\t\t\t)\n\
         \t\t\t(polyline\n\t\t\t\t(pts (xy 1.27 1.27) (xy 1.27 -1.27) (xy -1.27 0))\n\
         \t\t\t\t(stroke (width 0.254) (type default)) (fill (type none))\n\t\t\t)\n\t\t)\n\
         \t\t(symbol \"D_1_1\"\n{}{}\t\t)\n\t\t(embedded_fonts no)\n\t)\n",
        lib_head("Device:D", "D", "D", "Diode"),
        lib_pin("1", "K", "passive", 0.0, 3.81, 270.0, 1.27),
        lib_pin("2", "A", "passive", 0.0, -3.81, 90.0, 1.27),
    )
}

/// A one-pin power symbol. `power_attr` is the raw text written as the first
/// child of the library symbol: KiCAD writes `(power)` for a rescued symbol and
/// `(power global)` for an ordinary one; an empty string writes no marker at
/// all, which is what a non-power symbol looks like.
fn lib_symbol_power(lib_id: &str, value: &str, power_attr: &str) -> String {
    let base = lib_id.rsplit(':').next().unwrap_or(lib_id);
    let marker = if power_attr.is_empty() {
        String::new()
    } else {
        format!("\t\t{power_attr}\n")
    };
    format!(
        "\t(symbol {}\n{}\
         \t\t(pin_numbers (hide yes))\n\t\t(pin_names (offset 0))\n\
         \t\t(exclude_from_sim no)\n\t\t(in_bom yes)\n\t\t(on_board yes)\n\t\t(in_pos_files yes)\n\
         \t\t(property \"Reference\" \"#PWR\" (at 0 -6.35 0) {})\n\
         \t\t(property \"Value\" {} (at 0 3.81 0) {})\n\
         \t\t(property \"Footprint\" \"\" (at 0 0 0) {})\n\
         \t\t(property \"Datasheet\" \"\" (at 0 0 0) {})\n\
         \t\t(property \"Description\" {} (at 0 0 0) {})\n\
         \t\t(symbol {}\n\
         \t\t\t(polyline\n\t\t\t\t(pts (xy 0 0) (xy 0 -1.27) (xy 1.27 -1.27) (xy 0 -2.54) (xy -1.27 -1.27) (xy 0 -1.27) (xy 0 0))\n\
         \t\t\t\t(stroke (width 0) (type solid)) (fill (type none))\n\t\t\t)\n\t\t)\n\
         \t\t(symbol {}\n{}\t\t)\n\t\t(embedded_fonts no)\n\t)\n",
        q(lib_id),
        marker,
        font_hidden(),
        q(value),
        font(),
        font_hidden(),
        font_hidden(),
        q(&format!(
            "Power symbol creates a global label with name \"{value}\""
        )),
        font_hidden(),
        q(&format!("{base}_0_1")),
        q(&format!("{base}_1_1")),
        lib_pin("1", "GND", "power_in", 0.0, 0.0, 90.0, 0.0),
    )
}

fn property(name: &str, value: &str, x: f64, y: f64, hide: bool) -> String {
    let hide = if hide { "\n\t\t\t\t(hide yes)" } else { "" };
    format!(
        "\t\t(property {} {}\n\t\t\t(at {x} {y} 0)\n\t\t\t(effects\n\t\t\t\t(font\n\t\t\t\t\t(size 1.27 1.27)\n\t\t\t\t)\n\t\t\t){hide}\n\t\t)\n",
        q(name),
        q(value)
    )
}

fn placed(
    lib_id: &str,
    reference: &str,
    value: &str,
    x: f64,
    y: f64,
    pins: &[&str],
    project: &str,
) -> String {
    let mut s = format!(
        "\t(symbol\n\t\t(lib_id {})\n\t\t(at {x} {y} 0)\n\t\t(unit 1)\n\
         \t\t(exclude_from_sim no)\n\t\t(in_bom yes)\n\t\t(on_board yes)\n\t\t(dnp no)\n\t\t(uuid {})\n",
        q(lib_id),
        q(&uid(reference))
    );
    s += &property("Reference", reference, x, y - 6.35, false);
    s += &property("Value", value, x, y + 6.35, false);
    s += &property("Footprint", "", x, y, true);
    s += &property("Datasheet", "~", x, y, true);
    s += &property("Description", "", x, y, true);
    for p in pins {
        s += &format!(
            "\t\t(pin {}\n\t\t\t(uuid {})\n\t\t)\n",
            q(p),
            q(&pin_uuid(lib_id, p))
        );
    }
    s += &format!(
        "\t\t(instances\n\t\t\t(project {}\n\t\t\t\t(path \"/{SHEET_UUID}\"\n\t\t\t\t\t(reference {}) (unit 1)\n\t\t\t\t)\n\t\t\t)\n\t\t)\n\t)\n",
        q(project),
        q(reference)
    );
    s
}

fn wire(a: (f64, f64), b: (f64, f64), seed: usize) -> String {
    let uid = uid(&format!("wire{seed}"));
    format!(
        "\t(wire\n\t\t(pts\n\t\t\t(xy {} {}) (xy {} {})\n\t\t)\n\
         \t\t(stroke\n\t\t\t(width 0)\n\t\t\t(type solid)\n\t\t)\n\t\t(uuid {})\n\t)\n",
        a.0,
        a.1,
        b.0,
        b.1,
        q(&uid)
    )
}

fn no_connect(x: f64, y: f64, seed: usize) -> String {
    let uid = uid(&format!("nc{seed}"));
    format!(
        "\t(no_connect\n\t\t(at {x} {y})\n\t\t(diameter 0)\n\t\t(uuid {})\n\t)\n",
        q(&uid)
    )
}

fn sheet(libs: &[String], body: &str, _project: &str, title: &str) -> String {
    format!(
        "(kicad_sch\n\t(version 20260306)\n\t(generator \"eeschema\")\n\t(generator_version \"10.0\")\n\
         \t(uuid \"{SHEET_UUID}\")\n\t(paper \"A4\")\n\t(title_block\n\t\t(title \"{title}\")\n\t)\n\
         \t(lib_symbols\n{}\
         \t)\n{}\
         \t(sheet_instances\n\t\t(path \"/\" (page \"1\"))\n\t)\n\t(embedded_fonts no)\n)\n",
        libs.concat(),
        body
    )
}

// ---------------------------------------------------------------------------
// Deck: 5 V across an equal resistive divider, referenced by a ground symbol.
// V1 -> R1 -> R2 -> ground. The midpoint must read 2.5 V and the ground net
// must be node `0` whatever namespace the ground symbol's library id carries.
//
//   kicad-cli 10.0.6 names the ground net `GND` in *both* variants.
// ---------------------------------------------------------------------------

/// `ground_lib_id` is the `lib_id` of the ground symbol and `power_attr` the
/// marker written into its `lib_symbols` entry.
fn divider(ground_lib_id: &str, power_attr: &str) -> String {
    let project = "divider";
    let libs = vec![
        lib_symbol_r(),
        lib_symbol_v(),
        lib_symbol_power(ground_lib_id, "GND", power_attr),
    ];
    let mut body = placed("Device:V", "V1", "5V", 70.0, 115.0, &["1", "2"], project);
    body += &placed("Device:R", "R1", "1k", 100.0, 100.0, &["1", "2"], project);
    body += &placed("Device:R", "R2", "1k", 100.0, 130.0, &["1", "2"], project);
    body += &placed(ground_lib_id, "#PWR01", "GND", 70.0, 145.0, &["1"], project);
    body += &wire((100.0, 96.19), (70.0, 96.19), 1);
    body += &wire((70.0, 96.19), (70.0, 111.19), 2);
    body += &wire((100.0, 103.81), (100.0, 126.19), 3);
    body += &wire((100.0, 133.81), (70.0, 133.81), 4);
    body += &wire((70.0, 133.81), (70.0, 118.81), 5);
    body += &wire((70.0, 133.81), (70.0, 145.0), 6);
    sheet(&libs, &body, project, "resistive divider")
}

/// Net name -> sorted `"REF.pin"` members, from the imported project.
fn net_members(p: &Project) -> BTreeMap<String, Vec<String>> {
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for c in &p.components {
        for (i, net) in c.nets.iter().enumerate() {
            if net.is_empty() {
                continue;
            }
            let label = c.pin_labels.get(i).cloned().unwrap_or_default();
            let num = label.split(':').next().unwrap_or("").to_string();
            out.entry(net.clone())
                .or_default()
                .push(format!("{}.{}", c.id, num));
        }
    }
    for v in out.values_mut() {
        v.sort();
    }
    out
}

fn dc_voltages(p: &Project) -> BTreeMap<String, f64> {
    let sch = p.compile().expect("compile");
    let dc = solve_dc(&sch).expect("dc");
    sch.nets
        .iter()
        .enumerate()
        .map(|(index, net)| (net.name.clone(), dc.node_voltages[index]))
        .collect()
}

/// WA-07: the same divider, ground symbol rescued into `<project>-rescue:…`.
///
/// Before the fix the rescued ground was imported as an open `Connector`, the
/// schematic had no node `0` at all, and the divider came out as
/// `0 = 0 V, N0 = +2.5 V, N1 = -2.5 V` at exit 0 — the ground had become an
/// arbitrary floating node. KiCAD names the net `GND` in both variants.
#[test]
fn a_rescued_ground_symbol_is_still_the_reference_node() {
    let plain = parse_kicad_sch(&divider("power:GND", "(power)")).expect("power namespace");
    let rescued =
        parse_kicad_sch(&divider("div-rescue:GND-power", "(power)")).expect("rescue namespace");

    let plain_nets = net_members(&plain);
    let rescued_nets = net_members(&rescued);
    assert_eq!(
        plain_nets, rescued_nets,
        "the rescue namespace must not change the connectivity"
    );
    assert!(
        plain_nets.contains_key("0"),
        "the ground symbol must name node 0, got {:?}",
        plain_nets.keys().collect::<Vec<_>>()
    );

    // The ground symbol itself is a Ground marker, not a dangling connector.
    for p in [&plain, &rescued] {
        let pwr = p
            .components
            .iter()
            .find(|c| c.id == "#PWR01")
            .expect("ground symbol");
        assert_eq!(
            pwr.kind,
            ComponentKind::Ground,
            "a `(power)` ground symbol must import as Ground, diagnostics: {:?}",
            p.import_diagnostics
        );
        assert_eq!(pwr.nets, vec!["0".to_string()]);
    }

    // Same numbers as the plain sheet: 5 V on the top node, 2.5 V on the tap.
    let plain_dc = dc_voltages(&plain);
    let rescued_dc = dc_voltages(&rescued);
    assert_eq!(
        plain_dc, rescued_dc,
        "the rescue variant must solve identically"
    );
    let sorted: Vec<f64> = {
        let mut v: Vec<f64> = plain_dc.values().copied().collect();
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        v
    };
    assert_eq!(sorted.len(), 3, "three nodes: {plain_dc:?}");
    assert!((sorted[0]).abs() < 1e-9, "ground is 0 V: {plain_dc:?}");
    assert!(
        (sorted[1] - 2.5).abs() < 1e-6 && (sorted[2] - 5.0).abs() < 1e-6,
        "the divider must read 0 / 2.5 / 5 V, got {plain_dc:?}"
    );
}

/// WA-07: the marker is the signal, not the namespace. A rescued *rail*
/// (`div-rescue:+5V-power`) has no `power:` prefix but is still a power symbol,
/// so it names its net and gets the usual idealized source.
/// V1 -> R1 -> a rescued `+5V` rail, grounded below. The rail's own symbol sits
/// on the top node, so the rail and V1 drive the same net.
fn rescued_rail_sheet() -> String {
    let project = "divider";
    let libs = vec![
        lib_symbol_r(),
        lib_symbol_v(),
        lib_symbol_power("power:GND", "GND", "(power global)"),
        lib_symbol_power("div-rescue:+5V-power", "+5V", "(power)"),
    ];
    let mut body = placed("Device:V", "V1", "5V", 70.0, 115.0, &["1", "2"], project);
    body += &placed("Device:R", "R1", "1k", 100.0, 100.0, &["1", "2"], project);
    body += &placed("power:GND", "#PWR01", "GND", 70.0, 145.0, &["1"], project);
    body += &placed(
        "div-rescue:+5V-power",
        "#PWR02",
        "+5V",
        50.0,
        60.0,
        &["1"],
        project,
    );
    body += &wire((70.0, 96.19), (70.0, 111.19), 1);
    body += &wire((100.0, 96.19), (70.0, 96.19), 2);
    body += &wire((100.0, 103.81), (100.0, 120.0), 3);
    body += &wire((100.0, 120.0), (50.0, 120.0), 4);
    body += &wire((50.0, 120.0), (50.0, 60.0), 5);
    body += &wire((70.0, 118.81), (70.0, 145.0), 6);
    sheet(&libs, &body, project, "rescued rail")
}

#[test]
fn a_rescued_rail_symbol_is_still_a_power_symbol() {
    let text = rescued_rail_sheet();
    let p = parse_kicad_sch(&text).expect("rescued rail deck");
    let nets = net_members(&p);
    assert!(
        nets.contains_key("+5V"),
        "a rescued rail must name its net +5V, got {:?}",
        nets.keys().collect::<Vec<_>>()
    );
    let rail = p
        .components
        .iter()
        .find(|c| c.id == "#PWR02")
        .expect("rescued rail symbol");
    assert_eq!(
        rail.kind,
        ComponentKind::Power,
        "{:?}",
        p.import_diagnostics
    );
    // The rail is idealized as a 5 V source to node 0, exactly the way an
    // ordinary `power:+5V` symbol is (same id spelling as the Polivoks fixture:
    // `VP12V`, `VN12V`, `VP5V`).
    let source = p
        .components
        .iter()
        .find(|c| c.synthetic && c.id == "VP5V")
        .expect("idealized rail source");
    assert_eq!(source.nets, vec!["+5V".to_string(), "0".to_string()]);
    assert_eq!(source.value, 5.0);
    assert!(
        p.import_diagnostics
            .iter()
            .any(|d| d == "model-assumption: rail +5V idealized as an ideal 5 V source to net 0"),
        "the rail must be reported the way a `power:` rail is: {:?}",
        p.import_diagnostics
    );
}

/// WA-07: the mirror image of the fix — a *real* non-power symbol parked in a
/// rescue namespace must not be promoted to a power symbol (and therefore must
/// not become ground) just because its namespace looks odd.
#[test]
fn a_non_power_symbol_in_a_rescue_namespace_is_not_ground() {
    let project = "divider";
    // Same body graphics and pin as a ground symbol, no `(power)` marker and a
    // Value that is not a ground name: from `lib_symbols` alone this is an
    // ordinary one-pin part, whatever the namespace says.
    let libs = vec![
        lib_symbol_r(),
        lib_symbol_v(),
        lib_symbol_power("power:GND", "GND", "(power global)"),
        lib_symbol_power("div-rescue:Fabricator", "Fabricator", ""),
    ];
    let mut body = placed("Device:V", "V1", "5V", 70.0, 115.0, &["1", "2"], project);
    body += &placed("Device:R", "R1", "1k", 100.0, 100.0, &["1", "2"], project);
    body += &placed("Device:R", "R2", "1k", 100.0, 130.0, &["1", "2"], project);
    body += &placed("power:GND", "#PWR01", "GND", 70.0, 145.0, &["1"], project);
    body += &placed(
        "div-rescue:Fabricator",
        "FG1",
        "Fabricator",
        150.0,
        60.0,
        &["1"],
        project,
    );
    body += &wire((100.0, 96.19), (70.0, 96.19), 1);
    body += &wire((70.0, 96.19), (70.0, 111.19), 2);
    body += &wire((100.0, 103.81), (100.0, 126.19), 3);
    body += &wire((100.0, 133.81), (70.0, 133.81), 4);
    body += &wire((70.0, 133.81), (70.0, 118.81), 5);
    body += &wire((70.0, 133.81), (70.0, 145.0), 6);
    let text = sheet(
        &libs,
        &body,
        project,
        "non-power symbol in a rescue namespace",
    );

    let p = parse_kicad_sch(&text).expect("non-power rescue deck");
    let nets = net_members(&p);
    let fab = p.components.iter().find(|c| c.id == "FG1").expect("FG1");
    assert_ne!(
        fab.kind,
        ComponentKind::Ground,
        "a symbol without `(power)` must not become ground"
    );
    assert_ne!(
        fab.kind,
        ComponentKind::Power,
        "a symbol without `(power)` must not become a power symbol"
    );
    assert!(
        !nets.contains_key(&fab.nets[0]) || fab.nets[0] != "0",
        "FG1 sits on its own net, got {:?}",
        fab.nets
    );
    // The real ground symbol still owns node 0.
    let ground = p
        .components
        .iter()
        .find(|c| c.id == "#PWR01")
        .expect("ground");
    assert_eq!(ground.kind, ComponentKind::Ground);
    assert_eq!(ground.nets, vec!["0".to_string()]);
}

// ---------------------------------------------------------------------------
// WA-10: one pin with nothing on the other end.
//
//   kicad-cli 10.0.6 on this sheet: net `unconnected-(C1-Pad2)` = [C1.2]
//   (and `unconnected-(D1-A-Pad2)` = [D1.2] for the diode variant, whose
//   library pin carries the name `A`).
// ---------------------------------------------------------------------------

/// `tail` is the component that dangles: `lib_id` plus its library block.
fn dangling_sheet(lib_id: &str, lib: String, tail_ref: &str, project: &str) -> String {
    let libs = vec![
        lib_symbol_r(),
        lib,
        lib_symbol_v(),
        lib_symbol_power("power:GND", "GND", "(power global)"),
    ];
    let mut body = placed("Device:V", "V1", "5V", 70.0, 115.0, &["1", "2"], project);
    body += &placed("Device:R", "R1", "1k", 100.0, 100.0, &["1", "2"], project);
    body += &placed(lib_id, tail_ref, "10u", 100.0, 130.0, &["1", "2"], project);
    body += &placed("power:GND", "#PWR01", "GND", 70.0, 145.0, &["1"], project);
    body += &wire((100.0, 96.19), (70.0, 96.19), 1);
    body += &wire((70.0, 96.19), (70.0, 111.19), 2);
    body += &wire((100.0, 103.81), (100.0, 126.19), 3);
    body += &wire((70.0, 118.81), (70.0, 133.81), 4);
    body += &wire((70.0, 133.81), (70.0, 145.0), 5);
    sheet(&libs, &body, project, "one dangling pin")
}

fn singleton_nets(nets: &BTreeMap<String, Vec<String>>) -> Vec<&String> {
    nets.iter()
        .filter(|(_, members)| members.len() == 1)
        .map(|(name, _)| name)
        .collect()
}

fn dangling_diagnostics(p: &Project) -> Vec<&String> {
    p.import_diagnostics
        .iter()
        .filter(|d| d.contains("dangling pin"))
        .collect()
}

/// WA-10, decision 03-D2 variant A: name a single-pin net the way KiCAD names
/// it. Before the fix C1.2 sat on a fabricated `N2` and `import_diagnostics`
/// was empty, so the dangling pad was invisible until the solver failed with a
/// message that names no pin.
#[test]
fn a_dangling_pin_gets_the_net_name_kicad_gives_it() {
    let text = dangling_sheet("Device:C", lib_symbol_c(), "C1", "float");
    let p = parse_kicad_sch(&text).expect("float deck");
    let nets = net_members(&p);
    assert_eq!(
        singleton_nets(&nets),
        vec!["unconnected-(C1-Pad2)"],
        "the dangling net must carry KiCAD's name, got {nets:?}"
    );
    assert!(
        !nets.contains_key("N2"),
        "no fabricated N<n> name may survive, got {:?}",
        nets.keys().collect::<Vec<_>>()
    );
    let dangling = dangling_diagnostics(&p);
    assert_eq!(
        dangling.len(),
        1,
        "exactly one dangling pin must be reported: {:?}",
        p.import_diagnostics
    );
    assert!(
        dangling[0].contains("C1.2"),
        "the diagnostic must name the reference and the pin: {}",
        dangling[0]
    );
}

/// Same deck with a diode tail. Its library pin carries the name `A`, and KiCAD
/// keeps that name in the token: `unconnected-(D1-A-Pad1)`.
#[test]
fn a_dangling_named_pin_keeps_its_pin_name_in_the_net_name() {
    let text = dangling_sheet("Device:D", lib_symbol_d(), "D1", "floatd");
    let p = parse_kicad_sch(&text).expect("floatd deck");
    let nets = net_members(&p);
    assert_eq!(
        singleton_nets(&nets),
        vec!["unconnected-(D1-A-Pad2)"],
        "KiCAD puts the library pin name into the token, got {nets:?}"
    );
    assert!(
        dangling_diagnostics(&p).iter().any(|d| d.contains("D1.2")),
        "the diagnostic must name the reference and the pin: {:?}",
        p.import_diagnostics
    );
}

/// A pin the author marked `no_connect` is a decision, not a defect: it keeps
/// the empty net and produces no dangling-pin diagnostic.
#[test]
fn a_no_connect_pin_is_not_reported_as_dangling() {
    let project = "floatnc";
    let libs = vec![
        lib_symbol_r(),
        lib_symbol_c(),
        lib_symbol_v(),
        lib_symbol_power("power:GND", "GND", "(power global)"),
    ];
    let mut body = placed("Device:V", "V1", "5V", 70.0, 115.0, &["1", "2"], project);
    body += &placed("Device:R", "R1", "1k", 100.0, 100.0, &["1", "2"], project);
    body += &placed("Device:C", "C1", "10u", 100.0, 130.0, &["1", "2"], project);
    body += &placed("power:GND", "#PWR01", "GND", 70.0, 145.0, &["1"], project);
    body += &wire((100.0, 96.19), (70.0, 96.19), 1);
    body += &wire((70.0, 96.19), (70.0, 111.19), 2);
    body += &wire((100.0, 103.81), (100.0, 126.19), 3);
    body += &wire((70.0, 118.81), (70.0, 133.81), 4);
    body += &wire((70.0, 133.81), (70.0, 145.0), 5);
    body += &no_connect(100.0, 133.81, 6);
    let text = sheet(&libs, &body, project, "no_connect on the dangling pin");

    let p = parse_kicad_sch(&text).expect("no_connect deck");
    let c1 = p.components.iter().find(|c| c.id == "C1").expect("C1");
    assert_eq!(c1.nets[1], "", "a no_connect pin keeps the empty net");
    assert!(
        !p.import_diagnostics
            .iter()
            .any(|d| d.contains("dangling pin")),
        "a deliberate no_connect is not a defect: {:?}",
        p.import_diagnostics
    );
}

/// WA-10 must not touch a real design: Polivoks-Next-V4 has 27 KiCAD
/// `unconnected-(…)` nets, but every one of them sits on a `no_connect`
/// marker, so the import keeps its 61 nets and invents no new name.
///
/// Ground truth: `kicad-cli sch export netlist` reports 88 nets, 27 of them
/// singletons named `unconnected-(…)`, all of them pins marked no-connect.
#[test]
fn polivoks_invents_no_net_names() {
    let text = include_str!("fixtures/Polivoks-Next-V4.kicad_sch");
    let p = parse_kicad_sch(text).expect("KiCAD import");
    assert_eq!(p.components.len(), 167, "components");
    let nets: BTreeMap<String, Vec<String>> = net_members(&p);
    assert_eq!(nets.len(), 61, "nets");
    let singletons: Vec<&String> = nets
        .iter()
        .filter(|(_, members)| members.len() == 1)
        .map(|(name, _)| name)
        .collect();
    assert!(
        singletons.is_empty(),
        "Polivoks has no dangling pad: {singletons:?}"
    );
    assert!(
        !p.import_diagnostics
            .iter()
            .any(|d| d.contains("dangling pin")),
        "Polivoks must gain no dangling-pin diagnostics: {:?}",
        p.import_diagnostics
            .iter()
            .filter(|d| d.contains("dangling"))
            .collect::<Vec<_>>()
    );
}

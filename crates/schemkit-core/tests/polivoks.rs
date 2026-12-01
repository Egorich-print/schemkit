//! Regression test against a real KiCAD 10 design (Polivoks-Next-V4, an
//! analog-synth board). It pins down the importer behaviours that were wrong
//! before and that are easy to break:
//!
//! * mirrored + rotated symbols (pots, transistors) land on the right pins;
//! * every genuine connection is represented (no falsely "floating" pins);
//! * `no_connect` pins invent no nets of their own;
//! * several grounds (`GNDA`/`GNDD`) stay separate and are joined only by the
//!   `NT1` net tie, instead of being collapsed into one node;
//! * multi-unit parts and unmodelled parts (a BJT) are still imported.
//!
//! Ground truth for the connectivity was `kicad-cli sch export netlist`.

use std::collections::{BTreeSet, HashMap};

use schemkit_core::kicad::parse_kicad_sch;
use schemkit_core::project::{ComponentKind, Project};

fn project() -> Project {
    parse_kicad_sch(include_str!("fixtures/Polivoks-Next-V4.kicad_sch")).expect("KiCAD import")
}

/// Pin label for pin `num` of `ref` (labels look like `"3:V+"`).
fn pin_net(p: &Project, r#ref: &str, num: &str) -> String {
    let c = p
        .components
        .iter()
        .find(|c| c.id == r#ref)
        .unwrap_or_else(|| panic!("component {ref} missing"));
    for (i, label) in c.pin_labels.iter().enumerate() {
        let n = label.split(':').next().unwrap_or("");
        if n == num {
            return c.nets[i].clone();
        }
    }
    panic!("{ref} has no pin {num} (labels {:?})", c.pin_labels);
}

fn pins_per_net(p: &Project) -> HashMap<&str, usize> {
    let mut count: HashMap<&str, usize> = HashMap::new();
    for c in &p.components {
        for n in &c.nets {
            if !n.is_empty() {
                *count.entry(n.as_str()).or_default() += 1;
            }
        }
    }
    count
}

#[test]
fn import_shape_is_stable() {
    let p = project();
    assert_eq!(p.components.len(), 167, "components");
    let nets: BTreeSet<&str> = p
        .components
        .iter()
        .flat_map(|c| c.nets.iter())
        .filter(|n| !n.is_empty())
        .map(String::as_str)
        .collect();
    assert_eq!(nets.len(), 61, "nets");
    // A rail symbol is kept as a drawable marker, and an unmodelled BJT is not
    // silently dropped from the sheet.
    assert!(p.components.iter().any(|c| c.kind == ComponentKind::Power));
    let q1 = p.components.iter().find(|c| c.id == "Q1").expect("Q1");
    assert_eq!(
        q1.kind,
        ComponentKind::Bjt,
        "BC847 must import as a transistor"
    );
    assert_eq!(q1.params.get("NPN").copied(), Some(1.0), "BC847 is NPN");
    assert!(p.components.iter().all(|c| c.id != "C15" && c.id != "C16"));
}

#[test]
fn no_pin_is_falsely_floating() {
    // Every pin that has a net must share it with at least one other pin. This
    // caught the mirror/rotation bug (Q1, RV1/RV3/RV4) and the jack that was
    // mis-classified as a ground symbol.
    let p = project();
    let count = pins_per_net(&p);
    let mut floating = Vec::new();
    for c in &p.components {
        let labels: Vec<String> = if c.pin_labels.len() == c.nets.len() {
            c.pin_labels.clone()
        } else {
            (1..=c.nets.len()).map(|i| i.to_string()).collect()
        };
        for (i, net) in c.nets.iter().enumerate() {
            if net.is_empty() {
                continue;
            }
            if count.get(net.as_str()).copied().unwrap_or(0) <= 1 {
                floating.push(format!("{}.{}", c.id, labels[i]));
            }
        }
    }
    assert!(floating.is_empty(), "floating pins: {floating:?}");
}

/// The radius a `no_connect` marker is matched to a pin with.
///
/// KiCAD writes millimetre coordinates, and the match is a float comparison, so
/// it cannot be exact — but the number is only meaningful against the fixture's
/// own geometry, and that is what this pins:
/// * every pin that this radius claims really sits **exactly** on its marker
///   (the measured distance is 4e-14 mm — the two coordinates are the same
///   float), and
/// * the closest pin the radius must *not* claim is 2.54 mm away, so a radius
///   grown past a fifth of that would start eating real pins.
///
/// The radius used to be a bare `0.02` that no assertion bounded: widening it
/// to 2.0 mm (×100) left this file green, because nothing ever said how close
/// the nearest innocent pin is.
const NO_CONNECT_RADIUS_MM: f64 = 0.02;

#[test]
fn no_connect_pins_create_no_nets() {
    let p = project();
    assert!(!p.no_connects.is_empty(), "expected no_connect markers");
    let mut claimed = 0usize;
    let mut nearest_innocent = f64::INFINITY;
    for c in p.components.iter() {
        for (i, pt) in c.pin_pts.iter().enumerate() {
            let distance = p
                .no_connects
                .iter()
                .map(|nc| (nc[0] - pt[0]).hypot(nc[1] - pt[1]))
                .fold(f64::INFINITY, f64::min);
            let marked = distance < NO_CONNECT_RADIUS_MM;
            if marked {
                claimed += 1;
                assert!(
                    distance < 1e-9,
                    "{}.{} is only {distance} mm from its no_connect marker",
                    c.id,
                    i
                );
                assert!(
                    c.nets[i].is_empty(),
                    "{}.{} sits on a no_connect but got net '{}'",
                    c.id,
                    i,
                    c.nets[i]
                );
            } else {
                nearest_innocent = nearest_innocent.min(distance);
            }
        }
    }
    assert!(claimed > 0, "the fixture has no no_connect pins at all");
    assert!(
        NO_CONNECT_RADIUS_MM * 20.0 < nearest_innocent,
        "the match radius {NO_CONNECT_RADIUS_MM} mm has grown into the nearest \
         unmarked pin at {nearest_innocent} mm"
    );
}

#[test]
fn grounds_stay_separate_and_are_tied_by_nt1() {
    let p = project();
    let nt1 = p
        .components
        .iter()
        .find(|c| c.id == "NT1")
        .expect("NT1 tie");
    assert_eq!(nt1.nets.len(), 2, "net tie pins {:?}", nt1.nets);
    assert_ne!(
        nt1.nets[0], nt1.nets[1],
        "GNDA/GNDD must not be collapsed: {:?}",
        nt1.nets
    );
    let joined: BTreeSet<&str> = nt1.nets.iter().map(String::as_str).collect();
    assert!(
        joined.contains("0") && joined.contains("GNDD"),
        "net tie should bridge 0 and GNDD, got {joined:?}"
    );
}

#[test]
fn mirrored_symbols_are_wired_like_kicad() {
    // Ground truth from `kicad-cli sch export netlist`.
    let p = project();
    assert_eq!(pin_net(&p, "RV1", "1"), "+12V", "pot end A");
    assert_eq!(pin_net(&p, "RV1", "3"), "-12V", "pot end B");
    assert_eq!(pin_net(&p, "Q1", "3"), "+12V", "BJT collector");
    assert_eq!(
        pin_net(&p, "Q1", "1"),
        "0",
        "BJT base on the analogue ground"
    );
    assert_eq!(pin_net(&p, "TP11", "1"), "Notch Out", "test point");
    // The jack is a connector, not a ground symbol.
    let jack = p
        .components
        .iter()
        .find(|c| c.id == "JackIN1")
        .expect("jack");
    assert_ne!(jack.kind, ComponentKind::Ground);
    assert!(
        jack.pin_labels.iter().any(|l| l.starts_with("T")),
        "jack pins {:?}",
        jack.pin_labels
    );
}

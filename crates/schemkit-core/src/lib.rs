//! SchemKit core: a small SPICE-like circuit simulator.
//!
//! MVP features: resistor/capacitor/inductor/voltage-source/current-source/diode
//! components; DC operating point (Newton-Raphson for diodes); backward-Euler
//! transient; and AC small-signal sweeps. Analyses use Modified Nodal Analysis
//! with dense Gaussian elimination.

pub mod complex;
pub mod devices;
pub mod expr;
pub mod kicad;
pub mod measure;
pub mod mna;
pub mod netlist;
pub mod pcb;
pub mod project;
pub mod results;
pub mod schematic;
pub mod solver;
pub mod unit;

pub use complex::{Cx, solve_complex};
pub use measure::{MeasResult, Spectrum, parse_meas, psd, spectral_slope};
pub use mna::System;
pub use pcb::{ParityReport, Pcb, parity, parse_kicad_pcb};
pub use project::{ComponentKind, Project, ProjectComponent, Wire};
pub use schematic::{Component, Net, Schematic, SourceWaveform};
pub use solver::{AcResult, DcResult, TransientResult, solve_ac, solve_dc, solve_transient};

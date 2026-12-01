import { invoke } from '@tauri-apps/api/core';
import { open, save } from '@tauri-apps/plugin-dialog';

export type Kind = 'dc' | 'tran' | 'ac';

export interface GraphComponent {
  kind: string;
  name: string;
  pins: string[];
  pin_labels: string[];
  /** Absolute pin coordinates when imported from CAD (empty otherwise). */
  pin_pts: [number, number][];
  control: string[];
  value: string;
  /** Numeric value (ohms / farads / volts / ...) for editable components. */
  value_num: number;
  /** Real CAD symbol graphics (polygons / circles) in sheet coordinates. */
  shapes: Shape[];
  /** Potentiometer wiper position in [0,1]. */
  wiper: number;
  /** Switch/button state: true = closed. */
  closed: boolean;
  /** True for potentiometers (wheel-tunable). */
  editable: boolean;
  /** True for switches (clickable). */
  toggle: boolean;
  /** Auto-generated helper part: solved but not drawn on the sheet. */
  synthetic: boolean;
}

export type Shape =
  | { t: 'Poly'; pts: [number, number][]; fill: boolean; width: number }
  | { t: 'Circle'; c: [number, number]; r: number; fill: boolean; width: number };

export interface CircuitGraph {
  title: string;
  nets: string[];
  components: GraphComponent[];
  diagnostics: string[];
  /**
   * The analyses the source document spells out itself (`.tran`, `.ac`, `UIC`).
   * The panel fields override these; the result says which of the two was used.
   */
  directives: Directives;
  /**
   * True when the importer could not read the whole sheet: what is on the canvas
   * is a subset of the document. `parity` treats the same flag as a difference
   * rather than a pass.
   */
  partial: boolean;
  /** True when real CAD geometry (pin_pts / sketch) is available. */
  geometry: boolean;
  /** Wire segments [x1, y1, x2, y2] in schematic units. */
  sketch: [number, number, number, number][];
  /** Net name per wire segment (parallel to `sketch`). */
  sketch_nets: string[];
  /** Net labels placed on the sheet. */
  labels: NetLabel[];
  /** No-connect markers ([x, y]). */
  no_connects: [number, number][];
}

export interface Directives {
  tran?: { tstep: number; tstop: number };
  ac?: { f0: number; f1: number; points: number };
  uic?: boolean;
}

export interface NetLabel {
  text: string;
  x: number;
  y: number;
  angle: number;
  global: boolean;
}

export interface Demo {
  id: string;
  name: string;
  kind: Kind;
  text: string;
}

/** Where a parameter came from: the panel, the deck, or the built-in default. */
export type ParamSource = 'panel' | 'deck' | 'default';

export interface Meta {
  components: number;
  nets: number;
  elapsed_ms: number;
  stimulus?: {
    kind: 'current' | 'source-defined';
    net?: string;
    magnitude_A?: number;
  };
  /**
   * The parameters the run actually used, each with its origin. A field the user
   * cleared used to fall back to a default in silence; the numbers now travel with
   * their provenance, so the header can show what was simulated.
   */
  used?: Record<string, number | boolean | ParamSource>;
  /** Set when the source document was only read in part. */
  partial?: boolean;
}

export interface Series {
  name: string;
  values: number[];
}

export interface AcSeries {
  name: string;
  magnitude: number[];
  /**
   * Degrees. A node with no AC response has no phase at all: the engine's
   * value is NaN and JSON carries it as `null`, so consumers must handle it.
   */
  phase: (number | null)[];
}

/** One `.meas` row, in the shape `--meas-json` writes. */
export interface Measurement {
  name: string;
  /**
   * A number where the measurement was taken. `no response` — the tool-wide marker
   * — where it was not: `0` is a measured zero this tool never took, and `null` in
   * a table of numbers reads as a value.
   */
  value: number | string;
  unit: string;
  ok: boolean;
  error: string | null;
}

/** The spectral slope of one transient trace, with the verdict core gave it. */
export interface PsdRow {
  bins: number;
  df: number;
  band: [number, number];
  mean_psd: number;
  /** How far the band mean sits below the strongest bin of the *whole record*. */
  band_below_peak_db: number;
  slope_db_per_decade: number;
  r2: number;
  fit_bins: number;
  character: 'band-too-narrow' | 'tone-in-band' | 'poor-fit' | 'no-signal-in-band' | 'noise-slope';
  warning: 'none' | 'narrow-band' | 'poor-fit' | 'tone-in-band';
  /** How far the strongest bin *of the band* stands above the band mean. */
  in_band_peak_db_above_mean: number | null;
}

export type Result =
  | ({ kind: 'dc'; node_voltages: Record<string, number> } & Common)
  | ({ kind: 'tran'; t: number[]; series: Series[] } & Common)
  | ({ kind: 'ac'; frequencies: number[]; series: AcSeries[] } & Common);

interface Common {
  meta: Meta;
  /** `.meas` rows of this run, whatever the analysis was. */
  measurements: Measurement[];
  /** How many of them failed. */
  failed: number;
  /** The dB floor the tool uses; `no response` in a dB column is this value. */
  db_floor_db: number;
  psd: PsdRow | null;
}

export interface AnalyzeOpts {
  dt?: number;
  tstop?: number;
  fstart?: number;
  fstop?: number;
  points?: number;
  /** Inject a 1 A AC current stimulus at this net (AC analysis only). */
  acIn?: string;
  /** Per-component value overrides (component id -> numeric value). */
  overrides?: Record<string, number>;
  /** Per-potentiometer wiper positions (component id -> [0,1]). */
  wipers?: Record<string, number>;
  /** Per-switch states (component id -> closed). */
  switches?: Record<string, boolean>;
  /** Start the transient from rest (SPICE `UIC`). Defaults to the deck's `.tran`. */
  uic?: boolean;
  /** Net whose transient trace gets a PSD row (transient analyses only). */
  psdNode?: string;
}

export async function pickFile(): Promise<string | null> {
  const selected = await open({
    multiple: false,
    filters: [{ name: 'Circuit', extensions: ['kicad_sch', 'sch', 'skproj', 'cir'] }],
  });
  if (Array.isArray(selected)) return selected[0] ?? null;
  return selected ?? null;
}

export async function pickSavePath(defaultName: string): Promise<string | null> {
  const selected = await save({ defaultPath: defaultName });
  return selected ?? null;
}

export function sourceInfo(
  source: { path?: string; text?: string },
): Promise<CircuitGraph> {
  return invoke('source_info', source);
}

export function parseEngineeringValue(value: string): Promise<number> {
  return invoke('parse_engineering_value', { value });
}

export function analyzeSource(
  source: { path?: string; text?: string },
  kind: Kind,
  opts: AnalyzeOpts = {},
): Promise<Result> {
  return invoke('analyze_source', { ...source, kind, ...opts });
}

export function exportNetlist(
  source: { path?: string; text?: string },
  overrides: Record<string, number> = {},
  wipers: Record<string, number> = {},
  switches: Record<string, boolean> = {},
): Promise<string> {
  return invoke('export_netlist', { ...source, overrides, wipers, switches });
}

export function saveText(path: string, contents: string): Promise<void> {
  return invoke('save_text', { path, contents });
}

export function listDemos(): Promise<Demo[]> {
  return invoke('list_demos');
}

export function startupPath(): Promise<string | null> {
  return invoke('startup_path');
}

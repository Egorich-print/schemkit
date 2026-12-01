/**
 * The one number format of the front end.
 *
 * Four implementations used to live in this codebase — `fmt_eng` (Rust),
 * `eng` (App.svelte), `fmt` + `eng` (DcTable.svelte) and `fmt_tick`
 * (schemkit-plot) — and they disagreed on the two cases a reader notices: `1e-13`
 * printed `1.00e-13 Ω` in Rust and `1e-13` in TypeScript, and `0` printed `0 Ω`
 * in one and `0` in another. A table cell that says `1e-13` next to a label that
 * says `1.00e-13` is the same number spelled two ways, which is exactly what this
 * tool exists not to do, so the suffixes, the rounding and the zero live here and
 * nowhere else.
 *
 * The rules are those of the Rust `schemkit_ui::fmt_eng`, which the back end uses
 * for every value it renders; `format.ts` is its transcription, and
 * `the_one_number_formatter_agrees_with_the_rust_one` (in `src/lib.rs`) runs both
 * under `node` and compares the strings case by case.
 */

/**
 * `1000 -> "1 kΩ"`, `10e-6 -> "10 µF"`, `5 -> "5 V"`, `0 -> "0 Ω"`,
 * `1e-13 -> "1.00e-13 Ω"`.
 *
 * `unit` is appended verbatim, so the caller passes `"Ω"` or `" V"`: the space
 * belongs to the unit name, not to this function.
 */
export function fmtEng(v: number, unit: string): string {
  if (!Number.isFinite(v)) return String(v);
  if (v === 0) return `0 ${unit}`;
  const a = Math.abs(v);
  let scaled = v;
  let prefix = '';
  if (a >= 1e9) {
    [scaled, prefix] = [v / 1e9, 'G'];
  } else if (a >= 1e6) {
    [scaled, prefix] = [v / 1e6, 'M'];
  } else if (a >= 1e3) {
    [scaled, prefix] = [v / 1e3, 'k'];
  } else if (a >= 1) {
    [scaled, prefix] = [v, ''];
  } else if (a >= 1e-3) {
    [scaled, prefix] = [v * 1e3, 'm'];
  } else if (a >= 1e-6) {
    [scaled, prefix] = [v * 1e6, 'µ'];
  } else if (a >= 1e-9) {
    [scaled, prefix] = [v * 1e9, 'n'];
  } else if (a >= 1e-12) {
    [scaled, prefix] = [v * 1e12, 'p'];
  }
  // Below one pico — or a teravolt and above, where no suffix applies: Rust keeps
  // the bare scaled value in both cases, and only the sub-pico range falls back to
  // exponential notation.
  let num: string;
  if (prefix === '' && a < 1e-12) {
    // Rust `format!("{v:.2e}")` is `1.00e-13`; JavaScript's `toExponential(1)` is
    // `1.0e-13`, which is the disagreement this module exists to end.
    num = v.toExponential(2);
  } else {
    num = scaled
      .toFixed(3)
      .replace(/0+$/, '')
      .replace(/\.$/, '');
  }
  return `${num} ${prefix}${unit}`;
}

/**
 * A plain fixed-point reading for a table cell, where an engineering suffix is not
 * wanted but the digits must not collapse: `1e-13` may not read as `0.000000`.
 *
 * `null` is what the back end sends for "this cell has no reading" and is rendered
 * as an em dash, never as `0`.
 */
export function fmtReading(v: number | null, dash = '—'): string {
  if (v === null || !Number.isFinite(v)) return dash;
  const a = Math.abs(v);
  if (a >= 1e5 || (a < 1e-4 && v !== 0)) return v.toExponential(3);
  return v.toFixed(6);
}

/** `1.0 V` → `1 V`; the "voltage in millivolts" scale of the DC table. */
export function fmtVolts(v: number | null, dash = '—'): string {
  if (v === null || !Number.isFinite(v)) return dash;
  const a = Math.abs(v);
  if (a >= 1) return `${v.toFixed(3)} V`;
  if (a >= 1e-3) return `${(v * 1e3).toFixed(3)} mV`;
  if (a >= 1e-6) return `${(v * 1e6).toFixed(3)} µV`;
  return `${v.toExponential(2)} V`;
}
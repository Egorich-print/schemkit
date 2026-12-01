/**
 * Screen ↔ user-unit mapping for an `<svg width="100%" height="100%">` with a
 * `viewBox` and `preserveAspectRatio="xMidYMid meet"`.
 *
 * `meet` scales the viewBox by `min(box/viewBox)` and centres it, so the drawn
 * sheet is offset inside the element. Mapping a pointer position with
 * `(clientX - left) / width * W` ignores both the offset and the smaller scale:
 * on an A4 sheet in a 900×520 pane the horizontal error reaches ~27 sheet units
 * (9 mm) at the sheet edge, which is where a click on a symbol lands wrong.
 */

/** Scale and centring offset `meet` applies to a viewBox inside a box. */
export function letterbox(W: number, H: number, bw: number, bh: number) {
  const scale = Math.min(bw / W, bh / H);
  const safe = scale > 0 && isFinite(scale) ? scale : 1;
  return {
    scale: safe,
    offsetX: (bw - safe * W) / 2,
    offsetY: (bh - safe * H) / 2,
  };
}

/**
 * Pointer position in user units, given its offset from the element's top-left
 * corner. `dx`/`dy` are in CSS pixels of the element box.
 */
export function svgToUser(
  dx: number,
  dy: number,
  bw: number,
  bh: number,
  W: number,
  H: number,
): { x: number; y: number } {
  const { scale, offsetX, offsetY } = letterbox(W, H, bw, bh);
  return { x: (dx - offsetX) / scale, y: (dy - offsetY) / scale };
}

/** User units per CSS pixel, for a movement expressed as a pixel delta. */
export function svgUnitsPerPixel(bw: number, bh: number, W: number, H: number): number {
  const { scale } = letterbox(W, H, bw, bh);
  return 1 / scale;
}
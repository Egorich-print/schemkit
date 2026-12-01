<script lang="ts">
  import type { CircuitGraph, GraphComponent } from './api';
  import { layeredLayout } from './layout';
  import { svgToUser, svgUnitsPerPixel } from './viewbox';
  import Icon from './Icon.svelte';

  let {
    graph,
    onPotWiper,
    onPotValue,
    onSwitch,
    onPotMenu,
    query = '',
    focusId = null,
    focusNet = null,
    voltages = {},
    voltagesLabel = 'Net voltage',
  }: {
    graph: CircuitGraph | null;
    onPotWiper?: (name: string, factor: number) => void;
    onPotValue?: (name: string, factor: number) => void;
    onSwitch?: (name: string) => void;
    onPotMenu?: (name: string, x: number, y: number) => void;
    query?: string;
    focusId?: string | null;
    focusNet?: string | null;
    voltages?: Record<string, number>;
    /** What the colours mean for the current result (units differ per analysis). */
    voltagesLabel?: string;
  } = $props();

  const COLORS: Record<string, string> = {
    resistor: '#38bdf8',
    potentiometer: '#5eead4',
    capacitor: '#a78bfa',
    inductor: '#f472b6',
    vsource: '#34d399',
    isource: '#22d3ee',
    diode: '#fbbf24',
    led: '#fbbf24',
    opamp: '#fb923c',
    vcvs: '#fb923c',
    vccs: '#fb923c',
    cccs: '#fb923c',
    ccvs: '#fb923c',
    mosfet: '#f87171',
    bjt: '#f97316',
    bsource: '#22d3ee',
    connector: '#94a3b8',
    switch: '#fcd34d',
    ground: '#8b9bb0',
  };
  const colorOf = (k: string) => COLORS[k] ?? '#93a4b8';

  const SPAN: Record<string, number> = {
    resistor: 16,
    potentiometer: 16,
    capacitor: 16,
    inductor: 16,
    vsource: 15,
    isource: 15,
    diode: 15,
    led: 15,
    switch: 14,
    bjt: 18,
    bsource: 18,
  };
  const spanOf = (k: string) => SPAN[k] ?? 18;
  const SHOW_VALUE = new Set([
    'resistor',
    'potentiometer',
    'capacitor',
    'inductor',
    'vsource',
    'isource',
    'diode',
    'led',
    'mosfet',
  ]);

  let hovered = $state<number | null>(null);
  let k = $state(1);
  let tx = $state(0);
  let ty = $state(0);
  let dragging = $state(false);
  let moved = $state(false);
  let lastX = 0;
  let lastY = 0;
  let svgEl: SVGSVGElement | undefined = $state();
  let cw = $state(0);
  let chh = $state(0);

  const comps = $derived(graph?.components ?? []);

  let geomMode = $derived(
    !!graph &&
      !!graph.geometry &&
      (comps.some((c) => (c.pin_pts?.length ?? 0) >= 2) || (graph.sketch?.length ?? 0) > 0),
  );

  function centerOf(c: GraphComponent): [number, number] {
    const pts = c.pin_pts ?? [];
    if (pts.length) {
      return [
        pts.reduce((s, p) => s + p[0], 0) / pts.length,
        pts.reduce((s, p) => s + p[1], 0) / pts.length,
      ];
    }
    let minX = Infinity;
    let maxX = -Infinity;
    let minY = Infinity;
    let maxY = -Infinity;
    const acc = (x: number, y: number) => {
      minX = Math.min(minX, x);
      maxX = Math.max(maxX, x);
      minY = Math.min(minY, y);
      maxY = Math.max(maxY, y);
    };
    for (const s of c.shapes ?? []) {
      if (s.t === 'Poly') for (const p of s.pts) acc(p[0], p[1]);
      else {
        acc(s.c[0] - s.r, s.c[1] - s.r);
        acc(s.c[0] + s.r, s.c[1] + s.r);
      }
    }
    if (minX === Infinity) return [0, 0];
    return [(minX + maxX) / 2, (minY + maxY) / 2];
  }

  // Net labels are positioned exactly like KiCAD: the anchor is the connection
  // point and the text/flag extends along the label's rotation.
  //   0 -> +x (right), 90 -> -y (up), 180 -> -x (left), 270 -> +y (down)
  let labels = $derived.by(() => {
    const fs = Math.max(1.1, 8 * u);
    return (graph?.labels ?? []).map((l) => {
      const a = (((Math.round((l.angle ?? 0) / 90) * 90) % 360) + 360) % 360;
      const tw = Math.max(fs * 1.2, (l.text?.length ?? 1) * fs * 0.58);
      const h = fs * 1.5;
      const tip = l.global ? fs * 0.62 : 0;
      const pad = l.global ? fs * 0.5 : fs * 0.22;
      const x0 = tip;
      const x1 = tip + tw + 2 * pad;
      const baseline = l.global ? fs * 0.36 : -fs * 0.18;
      const tx = x0 + pad;
      const poly = l.global
        ? `${x0},${-h / 2} ${x1},${-h / 2} ${x1},${h / 2} ${x0},${h / 2} 0,0`
        : '';
      const base = `translate(${l.x} ${l.y})`;
      if (a === 180) {
        // mirrored flag, but text stays upright and right-justified
        return {
          text: l.text,
          net: l.text,
          fs,
          poly,
          polyTransform: `${base} scale(-1 1)`,
          textTransform: '',
          textX: l.x - tx,
          textY: l.y + baseline,
          anchor: 'end' as const,
        };
      }
      const textTransform = a === 90 ? `${base} rotate(-90)` : a === 270 ? `${base} rotate(90)` : base;
      return {
        text: l.text,
        net: l.text,
        fs,
        poly,
        polyTransform: base,
        textTransform,
        textX: tx,
        textY: baseline,
        anchor: 'start' as const,
      };
    });
  });

  /** Bounding box [minX, minY, maxX, maxY] of a component's drawn geometry. */
  function bboxOf(c: GraphComponent): [number, number, number, number] | null {
    let minX = Infinity;
    let minY = Infinity;
    let maxX = -Infinity;
    let maxY = -Infinity;
    const acc = (x: number, y: number) => {
      minX = Math.min(minX, x);
      maxX = Math.max(maxX, x);
      minY = Math.min(minY, y);
      maxY = Math.max(maxY, y);
    };
    for (const pt of c.pin_pts ?? []) acc(pt[0], pt[1]);
    for (const s of c.shapes ?? []) {
      if (s.t === 'Poly') for (const q of s.pts) acc(q[0], q[1]);
      else {
        acc(s.c[0] - s.r, s.c[1] - s.r);
        acc(s.c[0] + s.r, s.c[1] + s.r);
      }
    }
    if (minX === Infinity) return null;
    return [minX, minY, maxX, maxY];
  }

  let parts = $derived(
    comps
      .map((c, i) => {
        const [cx, cy] = centerOf(c);
        const box = geomMode && (c.editable || c.toggle) ? bboxOf(c) : null;
        return { c, i, cx, cy, box };
      })
      .filter((p) => !p.c.synthetic),
  );

  let bounds = $derived.by(() => {
    const xs: number[] = [];
    const ys: number[] = [];
    const push = (x: number, y: number) => {
      xs.push(x);
      ys.push(y);
    };
    for (const c of comps) {
      for (const pt of c.pin_pts ?? []) push(pt[0], pt[1]);
      for (const s of c.shapes ?? []) {
        if (s.t === 'Poly') for (const p of s.pts) push(p[0], p[1]);
        else {
          push(s.c[0] - s.r, s.c[1] - s.r);
          push(s.c[0] + s.r, s.c[1] + s.r);
        }
      }
    }
    for (const s of graph?.sketch ?? []) {
      push(s[0], s[1]);
      push(s[2], s[3]);
    }
    if (!xs.length) return null;
    let minX = Infinity;
    let maxX = -Infinity;
    let minY = Infinity;
    let maxY = -Infinity;
    for (const x of xs) {
      minX = Math.min(minX, x);
      maxX = Math.max(maxX, x);
    }
    for (const y of ys) {
      minY = Math.min(minY, y);
      maxY = Math.max(maxY, y);
    }
    const span = Math.max(maxX - minX, maxY - minY, 1);
    const pad = span * 0.05;
    return {
      minX: minX - pad,
      minY: minY - pad,
      w: maxX - minX + pad * 2,
      h: maxY - minY + pad * 2,
    };
  });

  let W = $derived(geomMode && bounds ? bounds.w : cw > 40 ? cw : 900);
  let H = $derived(geomMode && bounds ? bounds.h : chh > 40 ? chh : 520);
  let ox = $derived(geomMode && bounds ? -bounds.minX : 0);
  let oy = $derived(geomMode && bounds ? -bounds.minY : 0);
  let u = $derived(geomMode && bounds ? Math.max(0.02, Math.min(2, bounds.w / 900)) : 1);

  // Auto-layout (netlist mode only).
  let edges = $derived(
    comps.map((c, i) => ({ a: c.pins[0], b: c.pins[1], c, i })).filter((e) => e.a && e.b),
  );
  let layoutEdges = $derived(
    comps
      .flatMap((c) => c.pins.slice(0, -1).map((a, index) => ({ a, b: c.pins[index + 1] })))
      .filter((e) => e.a && e.b),
  );
  let pos = $derived(
    geomMode ? {} : layeredLayout(graph?.nets ?? [], layoutEdges, W, H),
  );

  function makeGeo(c: GraphComponent, i: number, p: number[], q: number[]) {
    const dx = q[0] - p[0];
    const dy = q[1] - p[1];
    const len = Math.hypot(dx, dy) || 1;
    const ux = dx / len;
    const uy = dy / len;
    const mx = (p[0] + q[0]) / 2;
    const my = (p[1] + q[1]) / 2;
    const span = spanOf(c.kind);
    const scale = Math.max(0.5, Math.min(1, (len - 26) / (2 * span)));
    const halt = span * scale;
    const off = 20 * (uy >= 0 ? 1 : -1);
    return {
      c,
      i,
      p: { x: p[0], y: p[1] },
      q: { x: q[0], y: q[1] },
      ux,
      uy,
      mx,
      my,
      span,
      scale,
      halt,
      angle: (Math.atan2(dy, dx) * 180) / Math.PI,
      labelX: mx + -uy * off,
      labelY: my + ux * off,
    };
  }

  let geo = $derived.by(() => {
    if (geomMode) return [];
    return edges
      .map((e) => {
        const pa = pos[e.a];
        const pb = pos[e.b];
        if (!pa || !pb) return null;
        return makeGeo(e.c, e.i, [pa.x, pa.y], [pb.x, pb.y]);
      })
      .filter((g): g is NonNullable<typeof g> => g !== null);
  });

  let grounds = $derived(
    geomMode ? comps.map((c, i) => ({ c, i })).filter(({ c }) => c.kind === 'ground') : [],
  );

  // ---- search / highlight -------------------------------------------------
  let q = $derived((query ?? '').trim().toLowerCase());
  function matches(c: GraphComponent) {
    if (!q) return true;
    return `${c.name} ${c.kind} ${c.value}`.toLowerCase().includes(q);
  }
  let anyMatch = $derived(q ? comps.some((c) => matches(c)) : false);
  let hoveredKind = $derived(
    hovered !== null ? (parts.find((p) => p.i === hovered)?.c.kind ?? null) : null,
  );

  function partOp(i: number, c: GraphComponent): number {
    let o = 1;
    if (hovered !== null && hovered !== i) o = 0.3;
    if (q && anyMatch && !matches(c)) o = Math.min(o, 0.12);
    if (focusNet && !(c.pins ?? []).includes(focusNet)) o = Math.min(o, 0.12);
    return o;
  }
  function wireOp(net: string): number {
    if (focusNet) return net === focusNet ? 1 : 0.1;
    return 0.95;
  }

  // ---- net voltage colouring ---------------------------------------------
  let vmax = $derived.by(() => {
    let max = 1e-9;
    for (const value of Object.values(voltages)) {
      if (isFinite(value)) max = Math.max(max, Math.abs(value));
    }
    return max;
  });
  function mix(a: number[], b: number[], t: number): string {
    return `rgb(${a.map((x, i) => Math.round(x + (b[i] - x) * t)).join(',')})`;
  }
  function netColor(net: string | undefined): string {
    if (!net) return '#5b7a97';
    const v = voltages[net];
    if (v === undefined || !isFinite(v)) return '#5b7a97';
    const t = Math.min(1, Math.abs(v) / vmax);
    if (t < 0.03) return '#5b7a97';
    return v > 0 ? mix([91, 122, 151], [248, 113, 113], t) : mix([91, 122, 151], [96, 165, 250], t);
  }
  let hasVoltages = $derived(Object.keys(voltages).length > 0);

  // ---- interaction --------------------------------------------------------
  function toSvg(e: MouseEvent) {
    if (!svgEl) return { x: 0, y: 0 };
    const r = svgEl.getBoundingClientRect();
    return svgToUser(e.clientX - r.left, e.clientY - r.top, r.width, r.height, W, H);
  }

  function onWheel(e: WheelEvent) {
    e.preventDefault();
    const { x, y } = toSvg(e);
    const cx = (x - (tx + ox)) / k;
    const cy = (y - (ty + oy)) / k;
    // Potentiometer tuning must never steal plain zoom: it requires Alt
    // (Alt = wiper, Alt+Shift = value). Otherwise you can get stuck zoomed in
    // whenever the cursor happens to sit near a pot.
    if (e.altKey) {
      const thr = Math.max(3, 12 * u);
      let best: GraphComponent | null = null;
      let bd = Infinity;
      for (const p of parts) {
        if (!p.c.editable) continue;
        const d = Math.hypot(p.cx - cx, p.cy - cy);
        if (d < bd) {
          bd = d;
          best = p.c;
        }
      }
      if (best && bd < thr) {
        if (e.shiftKey) onPotValue?.(best.name, e.deltaY < 0 ? 1.15 : 1 / 1.15);
        else onPotWiper?.(best.name, e.deltaY < 0 ? 1.1 : 1 / 1.1);
        return;
      }
    }
    const nk = Math.min(8, Math.max(0.25, k * Math.exp(-e.deltaY * 0.0015)));
    tx = x - ox - ((x - (tx + ox)) * nk) / k;
    ty = y - oy - ((y - (ty + oy)) * nk) / k;
    k = nk;
  }

  function onPointerDown(e: PointerEvent) {
    dragging = true;
    moved = false;
    lastX = e.clientX;
    lastY = e.clientY;
    // Pointer capture is deferred until the pointer actually moves: capturing on
    // pointerdown retargets the subsequent `click` to the <svg>, which would
    // swallow clicks on components.
  }
  function onPointerMove(e: PointerEvent) {
    if (!dragging || !svgEl) return;
    const r = svgEl.getBoundingClientRect();
    const upx = svgUnitsPerPixel(r.width, r.height, W, H);
    const dx = (e.clientX - lastX) * upx;
    const dy = (e.clientY - lastY) * upx;
    if (!moved && Math.abs(dx) + Math.abs(dy) > 2 * u) {
      moved = true;
      try {
        (e.currentTarget as Element).setPointerCapture(e.pointerId);
      } catch {
        /* capture is best-effort */
      }
    }
    if (moved) {
      tx += dx;
      ty += dy;
    }
    lastX = e.clientX;
    lastY = e.clientY;
  }
  /** Nearest potentiometer/switch to a point given in schematic units. */
  function pickInteractive(cx: number, cy: number): GraphComponent | null {
    let best: GraphComponent | null = null;
    let bd = Infinity;
    for (const p of parts) {
      if (!p.c.editable && !p.c.toggle) continue;
      let d: number;
      if (p.box) {
        const dx = Math.max(p.box[0] - cx, 0, cx - p.box[2]);
        const dy = Math.max(p.box[1] - cy, 0, cy - p.box[3]);
        d = Math.hypot(dx, dy);
      } else {
        d = Math.hypot(p.cx - cx, p.cy - cy);
      }
      if (d < bd) {
        bd = d;
        best = p.c;
      }
    }
    const thr = geomMode ? Math.max(1.5, 5 * u) : 22;
    return best && bd <= thr ? best : null;
  }

  function onPointerUp(e: PointerEvent) {
    const wasDragging = dragging;
    dragging = false;
    if (!wasDragging || moved) return;
    const { x, y } = toSvg(e);
    const c = pickInteractive((x - (tx + ox)) / k, (y - (ty + oy)) / k);
    if (c) onPartClick(c, e);
  }
  function resetView() {
    k = 1;
    tx = 0;
    ty = 0;
  }

  /** Zoom about the centre of the viewport (used by the +/- buttons). */
  function zoomBy(f: number) {
    const nk = Math.min(8, Math.max(0.25, k * f));
    const sx = W / 2;
    const sy = H / 2;
    tx = sx - ox - ((sx - (tx + ox)) * nk) / k;
    ty = sy - oy - ((sy - (ty + oy)) * nk) / k;
    k = nk;
  }
  function toScreen(x: number, y: number): [number, number] {
    const r = svgEl?.getBoundingClientRect();
    if (!r) return [0, 0];
    const gx = x * k + tx + ox;
    const gy = y * k + ty + oy;
    return [r.left + (gx / W) * r.width, r.top + (gy / H) * r.height];
  }

  function onPartClick(c: GraphComponent, e?: { clientX: number; clientY: number }) {
    if (c.toggle) {
      onSwitch?.(c.name);
      return;
    }
    if (c.editable && onPotMenu) {
      const at: [number, number] = e
        ? [e.clientX, e.clientY]
        : toScreen(...(hasTap(c) ? potTap(c) : [c.pin_pts?.[0]?.[0] ?? 0, c.pin_pts?.[0]?.[1] ?? 0]));
      onPotMenu(c.name, at[0], at[1]);
    }
  }

  // ---- focus --------------------------------------------------------------
  function frame(cx: number, cy: number, zoom: number) {
    k = zoom;
    tx = W / 2 - ox - k * cx;
    ty = H / 2 - oy - k * cy;
  }
  $effect(() => {
    const f = focusId;
    if (!f || !geomMode) return;
    const p = parts.find((x) => x.c.name === f);
    if (p) frame(p.cx, p.cy, 3);
  });
  $effect(() => {
    const net = focusNet;
    if (!net || !geomMode) return;
    const xs: number[] = [];
    const ys: number[] = [];
    for (const c of comps) {
      (c.pins ?? []).forEach((n, idx) => {
        if (n === net && c.pin_pts?.[idx]) {
          xs.push(c.pin_pts[idx][0]);
          ys.push(c.pin_pts[idx][1]);
        }
      });
    }
    (graph?.sketch ?? []).forEach((s, i) => {
      if (graph?.sketch_nets?.[i] === net) {
        xs.push(s[0], s[2]);
        ys.push(s[1], s[3]);
      }
    });
    if (!xs.length) return;
    let minX = Infinity;
    let maxX = -Infinity;
    let minY = Infinity;
    let maxY = -Infinity;
    for (const x of xs) {
      minX = Math.min(minX, x);
      maxX = Math.max(maxX, x);
    }
    for (const y of ys) {
      minY = Math.min(minY, y);
      maxY = Math.max(maxY, y);
    }
    const span = Math.max(maxX - minX, maxY - minY, 1);
    frame(
      (minX + maxX) / 2,
      (minY + maxY) / 2,
      Math.min(6, (0.6 * Math.max(W, H)) / span),
    );
  });

  let gridSize = $derived(geomMode ? 2.54 : 28);
  let wireW = $derived(geomMode ? Math.max(0.25, 1.6 * u) : 1.8);
  let pinR = $derived(geomMode ? Math.max(0.6, 1.0 * u) : 5);
  let nameFs = $derived(geomMode ? Math.max(1.1, 8.5 * u) : 11.5);
  let valFs = $derived(geomMode ? Math.max(1.0, 7.5 * u) : 10.5);

  function displayValue(c: GraphComponent): string {
    if (c.kind === 'potentiometer') return `${c.value} @ ${Math.round((c.wiper ?? 0.5) * 100)}%`;
    if (c.kind === 'switch') return c.closed ? 'closed' : 'open';
    return c.value;
  }

  function hasTap(c: GraphComponent): boolean {
    return c.kind === 'potentiometer' && (c.pin_pts?.length ?? 0) >= 3;
  }
  function potTap(c: GraphComponent): [number, number] {
    const pts = c.pin_pts ?? [];
    const w = Math.max(0, Math.min(1, c.wiper ?? 0.5));
    return [pts[0][0] + (pts[2][0] - pts[0][0]) * w, pts[0][1] + (pts[2][1] - pts[0][1]) * w];
  }

  function symbol(kind: string, color: string, span: number): string {
    const s = span;
    switch (kind) {
      case 'resistor':
        return `<line x1="${-s}" y1="0" x2="-11" y2="0" stroke="${color}"/><rect x="-11" y="-6.5" width="22" height="13" rx="2" fill="var(--panel-2)" stroke="${color}" stroke-width="1.6"/><line x1="11" y1="0" x2="${s}" y2="0" stroke="${color}"/>`;
      case 'potentiometer':
        return `<line x1="${-s}" y1="0" x2="-11" y2="0" stroke="${color}"/><rect x="-11" y="-6.5" width="22" height="13" rx="2" fill="var(--panel-2)" stroke="${color}" stroke-width="1.6"/><line x1="11" y1="0" x2="${s}" y2="0" stroke="${color}"/><line x1="0" y1="-17" x2="0" y2="-8" stroke="${color}" stroke-width="1.5"/><polygon points="0,-7 -3.4,-12 3.4,-12" fill="${color}"/>`;
      case 'capacitor':
        return `<line x1="${-s}" y1="0" x2="-3" y2="0" stroke="${color}"/><line x1="-3" y1="-9" x2="-3" y2="9" stroke="${color}" stroke-width="2"/><line x1="3" y1="-9" x2="3" y2="9" stroke="${color}" stroke-width="2"/><line x1="3" y1="0" x2="${s}" y2="0" stroke="${color}"/>`;
      case 'inductor':
        return `<line x1="${-s}" y1="0" x2="-12" y2="0" stroke="${color}"/><path d="M-12 0 a4 4 0 0 1 8 0 a4 4 0 0 1 8 0 a4 4 0 0 1 8 0" fill="none" stroke="${color}" stroke-width="1.6"/><line x1="12" y1="0" x2="${s}" y2="0" stroke="${color}"/>`;
      case 'vsource':
        return `<line x1="${-s}" y1="0" x2="-11" y2="0" stroke="${color}"/><circle cx="0" cy="0" r="11" fill="var(--panel-2)" stroke="${color}" stroke-width="1.6"/><line x1="-3.75" y1="-2.2" x2="-3.75" y2="2.2" stroke="${color}" stroke-width="1.6"/><line x1="-6" y1="0" x2="-1.5" y2="0" stroke="${color}" stroke-width="1.6"/><line x1="1.5" y1="0" x2="6" y2="0" stroke="${color}" stroke-width="1.6"/><line x1="11" y1="0" x2="${s}" y2="0" stroke="${color}"/>`;
      case 'isource':
        return `<line x1="${-s}" y1="0" x2="-11" y2="0" stroke="${color}"/><circle cx="0" cy="0" r="11" fill="var(--panel-2)" stroke="${color}" stroke-width="1.6"/><line x1="-5" y1="0" x2="5" y2="0" stroke="${color}" stroke-width="1.6"/><path d="M1.5 -3.5 L5 0 L1.5 3.5" fill="none" stroke="${color}" stroke-width="1.6"/><line x1="11" y1="0" x2="${s}" y2="0" stroke="${color}"/>`;
      case 'diode':
      case 'led':
        return `<line x1="${-s}" y1="0" x2="-6" y2="0" stroke="${color}"/><polygon points="-6,-8 -6,8 5,0" fill="var(--panel-2)" stroke="${color}" stroke-width="1.6"/><line x1="5" y1="-8" x2="5" y2="8" stroke="${color}" stroke-width="1.8"/><line x1="5" y1="0" x2="${s}" y2="0" stroke="${color}"/>`;
      case 'switch':
        return `<line x1="${-s}" y1="0" x2="-8" y2="0" stroke="${color}"/><circle cx="-8" cy="0" r="2.2" fill="${color}"/><circle cx="8" cy="0" r="2.2" fill="${color}"/><line x1="8" y1="0" x2="${s}" y2="0" stroke="${color}"/>`;
      case 'bsource':
        return `<line x1="${-s}" y1="0" x2="-11" y2="0" stroke="${color}"/><circle cx="0" cy="0" r="11" fill="var(--panel-2)" stroke="${color}" stroke-width="1.6" stroke-dasharray="3 2"/><text x="0" y="4" fill="${color}" font-size="10" text-anchor="middle">I</text><line x1="11" y1="0" x2="${s}" y2="0" stroke="${color}"/>`;
      case 'bjt':
        return `<circle cx="0" cy="0" r="12" fill="var(--panel-2)" stroke="${color}" stroke-width="1.6"/><line x1="-4" y1="-6" x2="-4" y2="6" stroke="${color}" stroke-width="2"/><line x1="-4" y1="-3.5" x2="7" y2="-10" stroke="${color}"/><line x1="-4" y1="3.5" x2="7" y2="10" stroke="${color}"/><line x1="-4" y1="0" x2="7" y2="0" stroke="${color}"/>`;
      default:
        return `<line x1="${-s}" y1="0" x2="${s}" y2="0" stroke="${color}"/><rect x="-20" y="-13" width="40" height="26" rx="5" fill="var(--panel-2)" stroke="${color}" stroke-width="1.6"/>`;
    }
  }

  function groundSymbol(x: number, y: number, s: number): string {
    return `<line x1="${x}" y1="${y}" x2="${x}" y2="${y + 8 * s}" stroke="#5f7186" stroke-width="${1.6 * s}"/><line x1="${x - 11 * s}" y1="${y + 8 * s}" x2="${x + 11 * s}" y2="${y + 8 * s}" stroke="#8b9bb0" stroke-width="${1.8 * s}"/><line x1="${x - 7 * s}" y1="${y + 13 * s}" x2="${x + 7 * s}" y2="${y + 13 * s}" stroke="#8b9bb0" stroke-width="${1.6 * s}"/><line x1="${x - 3 * s}" y1="${y + 18 * s}" x2="${x + 3 * s}" y2="${y + 18 * s}" stroke="#8b9bb0" stroke-width="${1.4 * s}"/>`;
  }
</script>

{#if graph && comps.length}
  <div class="view" bind:clientWidth={cw} bind:clientHeight={chh}>
    <svg
      bind:this={svgEl}
      viewBox="0 0 {W} {H}"
      width="100%"
      height="100%"
      preserveAspectRatio="xMidYMid meet"
      role="img"
      style="cursor: {dragging
        ? 'grabbing'
        : hoveredKind === 'potentiometer'
          ? 'ns-resize'
          : 'grab'}; touch-action: none;"
      onwheel={onWheel}
      onpointerdown={onPointerDown}
      onpointermove={onPointerMove}
      onpointerup={onPointerUp}
      onpointerleave={() => (dragging = false)}
    >
      <defs>
        <pattern id="grid" width={gridSize} height={gridSize} patternUnits="userSpaceOnUse">
          <path d="M{gridSize} 0H0V{gridSize}" fill="none" stroke="#16202c" stroke-width={geomMode ? 0.15 : 1} />
        </pattern>
      </defs>
      <rect width={W} height={H} fill="url(#grid)" rx="10" />

      <g transform="translate({tx + ox} {ty + oy}) scale({k})">
        {#if geomMode}
          {#each graph.sketch ?? [] as s, i}
            <line
              x1={s[0]}
              y1={s[1]}
              x2={s[2]}
              y2={s[3]}
              stroke={netColor(graph.sketch_nets?.[i])}
              stroke-width="1.3"
              vector-effect="non-scaling-stroke"
              stroke-linecap="round"
              opacity={wireOp(graph.sketch_nets?.[i] ?? '')}
            />
          {/each}

          {#each parts as p}
            <g
              opacity={partOp(p.i, p.c)}
              onmouseenter={() => (hovered = p.i)}
              onmouseleave={() => (hovered = null)}
              onkeydown={(e) => {
                if (e.key === 'Enter' || e.key === ' ') onPartClick(p.c);
              }}
              role="button"
              tabindex={p.c.editable || p.c.toggle ? 0 : -1}
              aria-label="{p.c.name}: {p.c.kind} {p.c.value}"
              style="cursor: {p.c.editable ? 'ns-resize' : p.c.toggle ? 'pointer' : 'default'}"
            >
              {#if p.box}
                <rect
                  x={p.box[0] - 0.6 * u}
                  y={p.box[1] - 0.6 * u}
                  width={Math.max(0.1, p.box[2] - p.box[0] + 1.2 * u)}
                  height={Math.max(0.1, p.box[3] - p.box[1] + 1.2 * u)}
                  fill="transparent"
                  stroke="none"
                  style="pointer-events: all"
                />
              {/if}
              {#each p.c.shapes ?? [] as sh}
                {#if sh.t === 'Poly'}
                  <polyline
                    points={sh.pts.map((q) => `${q[0]},${q[1]}`).join(' ')}
                    fill={sh.fill ? colorOf(p.c.kind) : 'none'}
                    fill-opacity={sh.fill ? 0.14 : 0}
                    stroke={colorOf(p.c.kind)}
                    stroke-width="1.1"
                    vector-effect="non-scaling-stroke"
                    stroke-linejoin="round"
                    stroke-linecap="round"
                  />
                {:else}
                  <circle
                    cx={sh.c[0]}
                    cy={sh.c[1]}
                    r={sh.r}
                    fill={sh.fill ? colorOf(p.c.kind) : 'none'}
                    fill-opacity={sh.fill ? 0.14 : 0}
                    stroke={colorOf(p.c.kind)}
                    stroke-width="1.1"
                    vector-effect="non-scaling-stroke"
                  />
                {/if}
              {/each}
              {#if p.c.toggle && p.c.closed && p.c.pin_pts?.length >= 2}
                <line
                  x1={p.c.pin_pts[0][0]}
                  y1={p.c.pin_pts[0][1]}
                  x2={p.c.pin_pts[1][0]}
                  y2={p.c.pin_pts[1][1]}
                  stroke="#fcd34d"
                  stroke-width={Math.max(0.3, 1.4 * u)}
                />
              {/if}
            </g>
          {/each}

          {#each parts as p}
            {@const tap = hasTap(p.c) ? potTap(p.c) : null}
            {#if tap}
              <g opacity={partOp(p.i, p.c)} style="pointer-events: none">
                <line
                  x1={tap[0]}
                  y1={tap[1]}
                  x2={p.c.pin_pts[1][0]}
                  y2={p.c.pin_pts[1][1]}
                  stroke="#5eead4"
                  stroke-width={Math.max(0.25, 1.2 * u)}
                />
                <circle cx={tap[0]} cy={tap[1]} r={Math.max(0.4, 1.8 * u)} fill="#5eead4" />
              </g>
            {/if}
          {/each}

          {#each grounds as gr}
            {#if !gr.c.shapes?.length}
              <g>{@html groundSymbol(gr.c.pin_pts[0][0], gr.c.pin_pts[0][1], u)}</g>
            {/if}
          {/each}

          {#each parts as p}
            {#each p.c.pin_pts ?? [] as pt, idx}
              <circle
                cx={pt[0]}
                cy={pt[1]}
                r={pinR}
                fill={netColor(p.c.pins?.[idx])}
                stroke="#0b0f14"
                stroke-width={Math.max(0.1, 0.5 * u)}
                opacity={partOp(p.i, p.c)}
              />
            {/each}
          {/each}

          {#if q && anyMatch}
            {#each parts as p}
              {#if matches(p.c)}
                <circle cx={p.cx} cy={p.cy} r={Math.max(6, 17 * u)} fill="none" stroke="#fbbf24" stroke-width={Math.max(0.35, 1.6 * u)} opacity="0.9" style="pointer-events: none" />
              {/if}
            {/each}
          {/if}

          {#each parts as p}
            {#if p.c.kind !== 'ground'}
              <text x={p.cx} y={p.cy - Math.max(1.5, 7 * u)} fill="#e6edf3" font-size={nameFs} font-weight="600" text-anchor="middle" paint-order="stroke" stroke="#0b0f14" stroke-width={Math.max(0.2, 1.2 * u)} opacity={partOp(p.i, p.c)} style="pointer-events: none">{p.c.kind === 'power' ? (p.c.pins?.[0] ?? p.c.name) : p.c.name}</text>
              {#if SHOW_VALUE.has(p.c.kind)}
                <text x={p.cx} y={p.cy + Math.max(2.5, 12 * u)} fill="#7c8ea3" font-size={valFs} text-anchor="middle" paint-order="stroke" stroke="#0b0f14" stroke-width={Math.max(0.2, 1.2 * u)} opacity={partOp(p.i, p.c)} style="pointer-events: none">{displayValue(p.c)}</text>
              {/if}
            {/if}
          {/each}

          <!-- net labels (the main connectivity carrier in KiCAD sheets) -->
          {#each labels as l}
            <g
              opacity={focusNet && l.net !== focusNet ? 0.15 : 1}
              style="pointer-events: none"
            >
              {#if l.poly}
                <polygon
                  points={l.poly}
                  transform={l.polyTransform}
                  fill={netColor(l.net)}
                  fill-opacity="0.1"
                  stroke={netColor(l.net)}
                  stroke-width={Math.max(0.15, 0.5 * u)}
                  stroke-linejoin="round"
                  vector-effect="non-scaling-stroke"
                />
              {/if}
              <text
                transform={l.textTransform || undefined}
                x={l.textX}
                y={l.textY}
                text-anchor={l.anchor}
                fill={netColor(l.net)}
                font-size={l.fs}
                fill-opacity="0.95"
                paint-order="stroke"
                stroke="#0b0f14"
                stroke-width={l.fs * 0.16}
              >{l.text}</text>
            </g>
          {/each}

          <!-- no-connect markers: pins the designer deliberately left open -->
          {#each graph.no_connects ?? [] as nc}
            <g style="pointer-events: none">
              <line
                x1={nc[0] - 0.7 * u}
                y1={nc[1] - 0.7 * u}
                x2={nc[0] + 0.7 * u}
                y2={nc[1] + 0.7 * u}
                stroke="#5b8def"
                stroke-width={Math.max(0.5, 1.2 * u)}
                vector-effect="non-scaling-stroke"
              />
              <line
                x1={nc[0] - 0.7 * u}
                y1={nc[1] + 0.7 * u}
                x2={nc[0] + 0.7 * u}
                y2={nc[1] - 0.7 * u}
                stroke="#5b8def"
                stroke-width={Math.max(0.5, 1.2 * u)}
                vector-effect="non-scaling-stroke"
              />
            </g>
          {/each}
        {:else}
          {#each geo as g}
            <g opacity={partOp(g.i, g.c)}>
              <line x1={g.p.x + g.ux * pinR} y1={g.p.y + g.uy * pinR} x2={g.mx - g.ux * g.halt} y2={g.my - g.uy * g.halt} stroke={colorOf(g.c.kind)} stroke-width={hovered === g.i ? wireW * 1.7 : wireW} stroke-linecap="round" />
              <line x1={g.mx + g.ux * g.halt} y1={g.my + g.uy * g.halt} x2={g.q.x - g.ux * pinR} y2={g.q.y - g.uy * pinR} stroke={colorOf(g.c.kind)} stroke-width={hovered === g.i ? wireW * 1.7 : wireW} stroke-linecap="round" />
            </g>
          {/each}
          {#each geo as g}
            <g transform="translate({g.mx} {g.my}) rotate({g.angle}) scale({g.scale})" onmouseenter={() => (hovered = g.i)} onmouseleave={() => (hovered = null)} role="img" aria-label="{g.c.name}: {g.c.kind}" opacity={partOp(g.i, g.c)}>{@html symbol(g.c.kind, colorOf(g.c.kind), g.span)}</g>
          {/each}
          {#each Object.entries(pos) as [name, p]}
            {#if name === '0'}
              <g>{@html groundSymbol(p.x, p.y, 1)}</g>
              <text x={p.x} y={p.y + 32} fill="#8b9bb0" font-size="11" text-anchor="middle">0</text>
            {:else}
              <circle cx={p.x} cy={p.y} r="5" fill={netColor(name)} stroke="#38bdf8" stroke-width="1.8" />
              <text x={p.x} y={p.y + 18} fill="#93a4b8" font-size="11.5" text-anchor="middle">{name}</text>
            {/if}
          {/each}
          {#each geo as g}
            <text x={g.labelX} y={g.labelY} fill="#e6edf3" font-size="11.5" font-weight="600" text-anchor="middle" paint-order="stroke" stroke="#0b0f14" stroke-width="3" style="pointer-events: none">{g.c.name}</text>
            <text x={g.labelX} y={g.labelY + 13} fill="#7c8ea3" font-size="10.5" text-anchor="middle" paint-order="stroke" stroke="#0b0f14" stroke-width="3" style="pointer-events: none">{g.c.value}</text>
          {/each}
        {/if}
      </g>
    </svg>

    <div class="overlay">
      <button class="ghost icon" title="Zoom out" onclick={() => zoomBy(1 / 1.3)}>−</button>
      <span class="zoom mono">{Math.round(k * 100)}%</span>
      <button class="ghost icon" title="Zoom in" onclick={() => zoomBy(1.3)}>+</button>
      <button class="ghost icon" title="Fit schematic (reset view)" onclick={resetView}>
        <Icon name="refresh" size={14} />
      </button>
      {#if geomMode && hasVoltages}
        <span class="legend" title={voltagesLabel}>
          <span class="legend-label">{voltagesLabel}</span>
          <span class="sw pos"></span>&nbsp;+<span class="sw neg"></span>&nbsp;−<span class="sw zer"></span>&nbsp;0
        </span>
      {/if}
      <span class="hint">
        {geomMode ? 'real CAD geometry' : 'auto layout'} · scroll = zoom
        {hoveredKind === 'potentiometer'
          ? ' · click to tune · alt+wheel = wiper · alt+shift+wheel = value'
          : geomMode
            ? ' · click a pot to tune · click a switch to toggle'
            : ''}
      </span>
    </div>
  </div>
{:else}
  <div class="empty">
    <p>No circuit loaded.</p>
    <p class="hint">Open a file or pick an example to see the schematic.</p>
  </div>
{/if}

<style>
  .view {
    position: relative;
    height: 100%;
    min-height: 440px;
  }
  svg {
    display: block;
    background: #0d141c;
    border: 1px solid var(--border-soft);
    border-radius: 12px;
  }
  .overlay {
    position: absolute;
    right: 10px;
    bottom: 10px;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 5px 8px;
    border-radius: 9px;
    background: rgba(11, 16, 22, 0.82);
    border: 1px solid var(--border-soft);
    backdrop-filter: blur(6px);
  }
  .zoom {
    font-size: 11px;
    color: var(--muted);
    min-width: 34px;
    text-align: right;
  }
  .legend {
    display: inline-flex;
    align-items: center;
    gap: 2px;
    font-size: 10.5px;
    color: var(--muted);
  }
  .legend-label {
    margin-right: 6px;
    color: var(--dim);
  }
  .sw {
    width: 9px;
    height: 9px;
    border-radius: 2px;
    display: inline-block;
  }
  .sw.pos {
    background: #f87171;
  }
  .sw.neg {
    background: #60a5fa;
  }
  .sw.zer {
    background: #5b7a97;
  }
  .overlay .hint {
    font-size: 10.5px;
    color: var(--dim);
  }
  .empty {
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    height: 100%;
    min-height: 280px;
    color: var(--muted);
    border: 1px dashed var(--border);
    border-radius: 12px;
    background: rgba(13, 20, 28, 0.5);
  }
  .empty p {
    margin: 3px 0;
  }
  .empty .hint {
    font-size: 12px;
    color: var(--dim);
  }
</style>

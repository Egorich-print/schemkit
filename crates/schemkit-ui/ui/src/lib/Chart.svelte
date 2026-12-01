<script lang="ts">
  import { svgToUser } from './viewbox';

  export interface ChartSeries {
    name: string;
    values: number[];
    color?: string;
  }

  let {
    x,
    series,
    logx = false,
    xlabel = '',
    ylabel = '',
    height = 380,
  }: {
    x: number[];
    series: ChartSeries[];
    logx?: boolean;
    xlabel?: string;
    ylabel?: string;
    height?: number;
  } = $props();

  const W = 900;
  const pad = { l: 66, r: 22, t: 20, b: 46 };
  const palette = ['#38bdf8', '#f472b6', '#a6e22e', '#fbbf24', '#fb923c', '#a78bfa', '#22d3ee'];

  let hidden = $state<Record<string, boolean>>({});
  let hoverIdx = $state<number | null>(null);
  let svgEl: SVGSVGElement | undefined = $state();

  let plotW = $derived(W - pad.l - pad.r);
  let plotH = $derived(height - pad.t - pad.b);

  let visible = $derived(series.filter((s) => !hidden[s.name]));

  function tx(v: number) {
    return logx ? Math.log10(Math.max(v, 1e-15)) : v;
  }

  let xv = $derived(x.map(tx));
  let xmin = $derived.by(() => {
    let min = Infinity;
    for (const value of xv) min = Math.min(min, value);
    return isFinite(min) ? min : 0;
  });
  let xmax = $derived.by(() => {
    let max = -Infinity;
    for (const value of xv) max = Math.max(max, value);
    return isFinite(max) ? max : 1;
  });

  let ymin = $derived.by(() => {
    let m = Infinity;
    for (const s of visible)
      for (const v of s.values) if (typeof v === 'number' && Number.isFinite(v) && v < m) m = v;
    return isFinite(m) ? m : 0;
  });
  let ymax = $derived.by(() => {
    let m = -Infinity;
    for (const s of visible)
      for (const v of s.values) if (typeof v === 'number' && Number.isFinite(v) && v > m) m = v;
    return isFinite(m) ? m : 1;
  });
  let ylo = $derived(ymin === ymax ? ymin - 1 : ymin - (ymax - ymin) * 0.06);
  let yhi = $derived(ymin === ymax ? ymax + 1 : ymax + (ymax - ymin) * 0.06);

  function px(v: number) {
    if (xmax === xmin) return pad.l;
    return pad.l + ((v - xmin) / (xmax - xmin)) * plotW;
  }
  function py(v: number) {
    if (typeof v !== 'number' || !isFinite(v)) return NaN;
    if (yhi === ylo) return pad.t;
    return pad.t + (1 - (v - ylo) / (yhi - ylo)) * plotH;
  }

  /** Screen point for a sample, or null when it cannot be drawn. */
  function point(v: number, i: number): string | null {
    const y = py(v);
    const screenX = px(xv[i]);
    // `isFinite(null)` is true in JS, so a JSON null would land on y = 0 and
    // be plotted as if it were a reading.
    if (typeof v !== 'number' || !Number.isFinite(y) || !Number.isFinite(screenX)) return null;
    return `${screenX},${y}`;
  }

  function niceTicks(min: number, max: number, count = 5): number[] {
    if (!isFinite(min) || !isFinite(max)) return [0, 1];
    if (min === max) return [min];
    const step0 = (max - min) / count;
    const mag = Math.pow(10, Math.floor(Math.log10(step0)));
    const norm = step0 / mag;
    const step = (norm < 1.5 ? 1 : norm < 3 ? 2 : norm < 7 ? 5 : 10) * mag;
    const out: number[] = [];
    for (let v = Math.ceil(min / step) * step; v <= max + step * 1e-6; v += step) {
      out.push(Math.abs(v) < step * 1e-6 ? 0 : v);
    }
    return out;
  }

  let xticks = $derived(logx ? [] : niceTicks(xmin, xmax, 6));
  let yticks = $derived(niceTicks(ylo, yhi, 5));

  let logTicks = $derived.by(() => {
    if (!logx || !xv.length) return [];
    const out: number[] = [];
    const lo = Math.floor(xmin);
    const hi = Math.ceil(xmax);
    for (let e = lo; e <= hi; e++) out.push(e);
    return out;
  });

  function fmt(v: number): string {
    // `isFinite(null)` is true, and null.toExponential() throws: a JSON null has
    // to be rejected before it reaches any formatting.
    if (typeof v !== 'number' || !isFinite(v)) return '';
    if (v === 0) return '0';
    const a = Math.abs(v);
    if (a >= 1e5 || a < 1e-3) return v.toExponential(1);
    if (a >= 1000) return v.toFixed(0);
    if (a >= 1) return v.toFixed(2).replace(/\.?0+$/, '');
    return v.toFixed(3);
  }
  function fx(v: number): string {
    if (!logx) return fmt(v);
    const e = Math.round(v);
    return `1e${e}`;
  }

  function onMove(e: MouseEvent) {
    if (!svgEl || !xv.length) return;
    const rect = svgEl.getBoundingClientRect();
    // The svg has no `height` and no CSS height, so the browser keeps the
    // viewBox aspect ratio and the mapping is the identity — but say so through
    // the letterbox helper rather than assuming it.
    const vx = svgToUser(e.clientX - rect.left, e.clientY - rect.top, rect.width, rect.height, W, height).x;
    let best = 0;
    let bestd = Infinity;
    for (let i = 0; i < xv.length; i++) {
      const d = Math.abs(px(xv[i]) - vx);
      if (d < bestd) {
        bestd = d;
        best = i;
      }
    }
    hoverIdx = best;
  }

  let cursorX = $derived(
    hoverIdx !== null && xv[hoverIdx] !== undefined ? px(xv[hoverIdx]) : null,
  );

  const legendFor = (s: ChartSeries, i: number) => s.color ?? palette[i % palette.length];

  let markers = $derived.by(() => {
    if (hoverIdx === null) return [];
    return series
      .map((s, i) => ({ s, i }))
      .filter(
        ({ s }) =>
          !hidden[s.name] &&
          typeof s.values[hoverIdx as number] === 'number' &&
          Number.isFinite(s.values[hoverIdx as number]),
      )
      .map(({ s, i }) => ({
        name: s.name,
        color: legendFor(s, i),
        value: s.values[hoverIdx as number],
        y: py(s.values[hoverIdx as number]),
      }));
  });

  let tip = $derived.by(() => {
    if (hoverIdx === null || cursorX === null) return null;
    const right = cursorX > W * 0.62;
    return {
      x: x[hoverIdx],
      lines: markers,
      posX: right ? cursorX - 200 : cursorX + 12,
      right,
      y: pad.t + 10,
    };
  });
</script>

<div class="chart">
  <svg
    bind:this={svgEl}
    viewBox="0 0 {W} {height}"
    width="100%"
    onmousemove={onMove}
    onmouseleave={() => (hoverIdx = null)}
    role="img"
  >
    {#each yticks as t}
      <line x1={pad.l} y1={py(t)} x2={pad.l + plotW} y2={py(t)} stroke="#18232f" stroke-width="1" />
      <text x={pad.l - 10} y={py(t) + 4} fill="#6b7f94" font-size="11" text-anchor="end">
        {fmt(t)}
      </text>
    {/each}

    {#if logx}
      {#each logTicks as e}
        <line
          x1={px(e)}
          y1={pad.t}
          x2={px(e)}
          y2={pad.t + plotH}
          stroke="#18232f"
          stroke-width="1"
        />
        <text x={px(e)} y={pad.t + plotH + 18} fill="#6b7f94" font-size="11" text-anchor="middle">
          {fx(e)}
        </text>
      {/each}
    {:else}
      {#each xticks as t}
        <line
          x1={px(t)}
          y1={pad.t}
          x2={px(t)}
          y2={pad.t + plotH}
          stroke="#18232f"
          stroke-width="1"
        />
        <text x={px(t)} y={pad.t + plotH + 18} fill="#6b7f94" font-size="11" text-anchor="middle">
          {fmt(t)}
        </text>
      {/each}
    {/if}

    <line x1={pad.l} y1={pad.t} x2={pad.l} y2={pad.t + plotH} stroke="#2b3b4d" />
    <line x1={pad.l} y1={pad.t + plotH} x2={pad.l + plotW} y2={pad.t + plotH} stroke="#2b3b4d" />

    {#if ylabel}
      <text
        x={16}
        y={pad.t + plotH / 2}
        fill="#6b7f94"
        font-size="11"
        transform="rotate(-90 16 {pad.t + plotH / 2})"
        text-anchor="middle"
      >
        {ylabel}
      </text>
    {/if}
    {#if xlabel}
      <text x={pad.l + plotW / 2} y={height - 6} fill="#6b7f94" font-size="11" text-anchor="middle">
        {xlabel}
      </text>
    {/if}

    {#each series as s, i}
      {#if !hidden[s.name]}
        <polyline
          fill="none"
          stroke={legendFor(s, i)}
          stroke-width="1.9"
          stroke-linejoin="round"
          points={s.values.map(point).filter((p) => p !== null).join(' ')}
        />
      {/if}
    {/each}

    {#if cursorX !== null}
      <line x1={cursorX} y1={pad.t} x2={cursorX} y2={pad.t + plotH} stroke="#4b647c" stroke-dasharray="3 3" />
      {#each markers as m}
        <circle cx={cursorX} cy={m.y} r="3.4" fill={m.color} />
      {/each}
    {/if}

    {#if tip}
      <g transform="translate({tip.posX} {tip.y})">
        <rect
          width="188"
          height={20 + tip.lines.length * 16}
          rx="7"
          fill="#0d151f"
          stroke="#2b3b4d"
        />
        <text x="10" y="15" fill="#93a4b8" font-size="11">
          {logx ? fx(tx(tip.x)) : fmt(tip.x)}
        </text>
        {#each tip.lines as l, i}
          <rect x="10" y={24 + i * 16} width="9" height="9" rx="2" fill={l.color} />
          <text x="26" y={32 + i * 16} fill="#c9d6e2" font-size="11">{l.name}</text>
          <text
            x="178"
            y={32 + i * 16}
            fill="#e6edf3"
            font-size="11"
            text-anchor="end"
            style="font-family: var(--mono)"
          >
            {fmt(l.value)}
          </text>
        {/each}
      </g>
    {/if}
  </svg>

  <div class="legend">
    {#each series as s, i}
      <button
        class="legend-item"
        class:off={hidden[s.name]}
        onclick={() => (hidden = { ...hidden, [s.name]: !hidden[s.name] })}
      >
        <span class="swatch" style="background: {legendFor(s, i)}"></span>
        {s.name}
      </button>
    {/each}
  </div>
</div>

<style>
  .chart {
    width: 100%;
  }
  svg {
    display: block;
    background: #0d141c;
    border: 1px solid var(--border-soft);
    border-radius: 12px;
  }
  .legend {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    margin-top: 8px;
  }
  .legend-item {
    font-size: 12px;
    padding: 4px 10px;
    background: var(--panel-2);
    border: 1px solid var(--border-soft);
    color: var(--text);
  }
  .legend-item.off {
    opacity: 0.4;
  }
  .swatch {
    width: 10px;
    height: 10px;
    border-radius: 3px;
    display: inline-block;
  }
</style>

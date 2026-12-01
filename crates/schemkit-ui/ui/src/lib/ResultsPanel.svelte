<script lang="ts">
  import type { Measurement, Result } from './api';
  import Chart from './Chart.svelte';
  import DcTable from './DcTable.svelte';
  import Icon from './Icon.svelte';

  let {
    result,
    nets = [],
    onNode,
  }: { result: Result | null; nets: string[]; onNode?: (name: string) => void } = $props();

  let acMode = $state<'db' | 'linear'>('db');
  let picked = $state<string[]>([]);

  // The one dB floor of the tool: `DB_FLOOR_DB` in
  // `crates/schemkit-core/src/measure.rs`, also used by `results.rs` for
  // `magnitude_series` and by the plot export. A node with no response reads as
  // this scale limit, never as its own invented -240 dB.
  const DB_FLOOR_DB = -600;

  let nodeNames = $derived(
    result && result.kind === 'ac'
      ? result.series.filter((s) => s.name !== '0').map((s) => s.name)
      : result && result.kind === 'tran'
        ? result.series.filter((s) => s.name !== '0').map((s) => s.name)
        : [],
  );

  // Prefer labelled nets (not auto-generated `N12`, not power rails) so the
  // default traces are the meaningful ones.
  let preferred = $derived(
    nodeNames.filter((n) => !/^N\d+$/.test(n) && !/^[+-]/.test(n)),
  );

  // Default to a readable handful of traces whenever the result changes.
  $effect(() => {
    void result;
    picked = (preferred.length >= 2 ? preferred : nodeNames).slice(0, 6);
  });

  let pickedSet = $derived(new Set(picked));
  function toggle(name: string) {
    picked = pickedSet.has(name) ? picked.filter((n) => n !== name) : [...picked, name];
  }

  let acNodes = $derived(
    result && result.kind === 'ac'
      ? result.series.filter((s) => s.name !== '0' && pickedSet.has(s.name))
      : [],
  );
  let magSeries = $derived(
    acNodes.map((s) => ({
      name: s.name,
      values: s.magnitude.map((m) =>
        acMode === 'db' ? Math.max(20 * Math.log10(m), DB_FLOOR_DB) : m,
      ),
    })),
  );
  // A node with no AC response has no phase: the engine's phase is NaN there
  // and arrives as `null`, which would draw a flat 0° trace as if it were a
  // reading. Keep such nodes in the magnitude chart, drop them from the phase.
  let phaseSeries = $derived(
    acNodes
      .filter((s) => s.magnitude.some((m) => Number.isFinite(m) && m > 0))
      .map((s) => ({
        name: s.name,
        values: s.phase.map((p) => (typeof p === 'number' ? p : NaN)),
      })),
  );
  let tranSeries = $derived(
    result && result.kind === 'tran'
      ? result.series.filter((s) => s.name !== '0' && pickedSet.has(s.name))
      : [],
  );

  let pickerOpen = $state(false);

  // 04-B4: `.meas` rows and the PSD row of this run. The whole of `measure.rs`
  // used to be CLI-only — the deck could carry a `.meas` line, the editor showed it,
  // and the app never showed what it asked for. A failed measurement keeps its row
  // and its reason here for the same reason it keeps them in `--meas-json`.
  let measurements = $derived(result?.measurements ?? []);
  let failed = $derived(result?.failed ?? 0);
  let psd = $derived(result?.psd ?? null);
  let isNumber = (v: Measurement['value']): v is number => typeof v === 'number';

  // 04-A13: the numbers the run actually used, each tagged with where it came
  // from. A field the user cleared used to fall back to a built-in default with
  // nothing on screen; the back end now returns the value *and* its origin, so the
  // header can say `dt=1e-5 (default)` instead of leaving the reader to guess.
  const PARAM_LABEL: Record<string, string> = {
    dt: 'dt',
    tstop: 'tstop',
    fstart: 'f start',
    fstop: 'f stop',
    points: 'points',
    uic: 'UIC',
  };

  let usedParams = $derived.by(() => {
    const used = result?.meta?.used;
    if (!used) return [] as { label: string; value: string; from: string }[];
    const rows: { label: string; value: string; from: string }[] = [];
    for (const [key, value] of Object.entries(used)) {
      const label = PARAM_LABEL[key.replace(/_from$/, '')];
      if (!label) continue;
      const from = typeof used[`${key}_from`] === 'string' ? String(used[`${key}_from`]) : '';
      const text =
        typeof value === 'boolean' ? (value ? 'on' : 'off') : typeof value === 'number' ? String(value) : String(value);
      rows.push({ label, value: text, from });
    }
    return rows;
  });
</script>

{#if !result}
  <div class="empty card">
    <Icon name="chart" size={30} />
    <p>No results yet</p>
    <span>Pick an analysis and press Run.</span>
  </div>
{:else}
  <div class="results fade-in">
    <div class="head">
      <span class="badge">{result.kind === 'dc' ? 'DC operating point' : result.kind === 'tran' ? 'Transient' : 'AC sweep'}</span>
      <span class="meta">
        {result.meta.components} components · {result.meta.nets} nets ·
        <span class="mono">{result.meta.elapsed_ms.toFixed(1)} ms</span>
        {#each usedParams as p}
          <span class="param" class:from-deck={p.from === 'deck'} class:from-default={p.from === 'default'}>
            {p.label}={p.value}{p.from && p.from !== 'panel' ? ` (${p.from})` : ''}
          </span>
        {/each}
        {#if result.meta.partial}
          <span class="param warn" title="The importer could not read the whole sheet; this result covers the part it did.">partial sheet</span>
        {/if}
      </span>
      <div class="spacer"></div>
      {#if result.kind !== 'dc'}
        <button class="ghost" onclick={() => (pickerOpen = !pickerOpen)}>
          <Icon name="sliders" /> Nodes ({picked.length}/{nodeNames.length})
        </button>
      {/if}
    </div>

    {#if measurements.length || psd}
      <div class="meas card">
        {#if measurements.length}
          <div class="section-title">
            Measurements{#if failed}
              <span class="failed">({failed} failed)</span>{/if}
          </div>
          <table>
            <tbody>
              {#each measurements as m}
                <tr class:bad={!m.ok}>
                  <td class="name mono">{m.name}</td>
                  <td class="value mono">
                    {m.ok && isNumber(m.value) ? m.value.toFixed(6) : String(m.value)}
                    {#if m.unit !== '1'}<span class="unit">{m.unit}</span>{/if}
                  </td>
                  <td class="why">{m.error ?? ''}</td>
                </tr>
              {/each}
            </tbody>
          </table>
        {/if}
        {#if psd}
          <!-- The verdict and the measurement behind it: a colour word may only
               follow a fit the core calls clean (04-D5/B). -->
          <div class="section-title psd">PSD of the transient</div>
          <div class="psd-line mono">
            band {psd.band[0].toPrecision(4)}…{psd.band[1].toPrecision(4)} Hz ·
            slope {psd.slope_db_per_decade.toFixed(2)} dB/decade
            (R² {psd.r2.toFixed(3)}, {psd.fit_bins} bins)
          </div>
          <div class="psd-line">
            {psd.character}
            {#if psd.in_band_peak_db_above_mean !== null}
              — the strongest bin of the band is
              {psd.in_band_peak_db_above_mean.toFixed(1)} dB above the band mean
            {/if}
          </div>
          <div class="psd-note">
            slope and R² are a least-squares fit over the band, not a measured property of the signal
          </div>
        {/if}
      </div>
    {/if}

    {#if result.kind !== 'dc' && pickerOpen}
      <div class="picker card">
        <div class="picker-head">
          <span class="section-title">Displayed nodes</span>
          <div class="picker-actions">
            <button class="ghost" onclick={() => (picked = (preferred.length >= 2 ? preferred : nodeNames).slice(0, 6))}>Top 6</button>
            <button class="ghost" onclick={() => (picked = [])}>None</button>
            <button class="ghost" onclick={() => (picked = [...nodeNames])}>All</button>
          </div>
        </div>
        <div class="chips">
          {#each nodeNames as n}
            <span class="chip" class:on={pickedSet.has(n)}>
              <button class="chip-name" onclick={() => toggle(n)} title="Show/hide trace">{n}</button>
              <button class="chip-goto" onclick={() => onNode?.(n)} title="Show in schematic">
                <Icon name="target" size={11} />
              </button>
            </span>
          {/each}
        </div>
      </div>
    {/if}

    {#if result.kind === 'dc'}
      <DcTable nodeVoltages={result.node_voltages} {nets} onPick={onNode} />
    {:else if result.kind === 'tran'}
      <Chart x={result.t} series={tranSeries} xlabel="time (s)" ylabel="voltage (V)" />
    {:else}
      <div class="ac-head">
        <div class="ac-title">
          <span class="section-title">Magnitude</span>
          {#if result.meta.stimulus?.kind === 'current'}
            <span class="stimulus">1 A current at {result.meta.stimulus.net}</span>
          {/if}
        </div>
        <div class="toggle">
          <button class:active={acMode === 'db'} onclick={() => (acMode = 'db')}>dB</button>
          <button class:active={acMode === 'linear'} onclick={() => (acMode = 'linear')}>linear</button>
        </div>
      </div>
      <Chart
        x={result.frequencies}
        series={magSeries}
        logx
        xlabel="frequency (Hz)"
        ylabel={acMode === 'db' ? 'magnitude (dB)' : '|V| (V)'}
        height={300}
      />
      <span class="section-title phase">Phase</span>
      <Chart
        x={result.frequencies}
        series={phaseSeries}
        logx
        xlabel="frequency (Hz)"
        ylabel="phase (°)"
        height={260}
      />
    {/if}
  </div>
{/if}

<style>
  .results {
    display: flex;
    flex-direction: column;
    gap: 14px;
  }
  .head {
    display: flex;
    align-items: center;
    gap: 14px;
  }
  .spacer {
    flex: 1;
  }
  .badge {
    font-size: 11px;
    font-weight: 700;
    letter-spacing: 0.05em;
    text-transform: uppercase;
    color: var(--accent);
    background: rgba(56, 189, 248, 0.12);
    border: 1px solid rgba(56, 189, 248, 0.3);
    padding: 4px 10px;
    border-radius: 999px;
  }
  .meta {
    font-size: 12px;
    color: var(--dim);
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 8px;
  }
  .param {
    font-family: ui-monospace, monospace;
    font-size: 11px;
    padding: 1px 6px;
    border-radius: 999px;
    border: 1px solid var(--border-soft);
    background: var(--panel-2);
  }
  .param.from-deck {
    border-color: rgba(56, 189, 248, 0.35);
  }
  .param.from-default {
    border-color: rgba(251, 191, 36, 0.4);
  }
  .param.warn {
    border-color: rgba(248, 113, 113, 0.5);
    color: #f87171;
  }
  .meas {
    padding: 10px 12px;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .meas table {
    width: 100%;
    border-collapse: collapse;
    font-size: 12px;
  }
  .meas td {
    padding: 2px 8px 2px 0;
    vertical-align: baseline;
  }
  .meas .name {
    color: var(--muted);
    width: 22%;
  }
  .meas .value {
    color: var(--text);
    white-space: nowrap;
  }
  .meas .unit {
    color: var(--dim);
    margin-left: 4px;
  }
  .meas .why {
    color: #f87171;
    font-size: 11px;
  }
  .meas tr.bad .value {
    color: var(--dim);
  }
  .failed {
    color: #f87171;
    margin-left: 6px;
  }
  .psd {
    margin-top: 6px;
  }
  .psd-line {
    font-size: 12px;
  }
  .psd-note {
    font-size: 11px;
    color: var(--dim);
  }
  .picker {
    padding: 10px 12px;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .picker-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
  }
  .picker-actions {
    display: flex;
    gap: 4px;
  }
  .picker-actions button {
    font-size: 11px;
    padding: 3px 8px;
  }
  .chips {
    display: flex;
    flex-wrap: wrap;
    gap: 5px;
    max-height: 140px;
    overflow: auto;
  }
  .chip {
    display: inline-flex;
    align-items: center;
    border-radius: 999px;
    background: var(--panel-2);
    border: 1px solid var(--border-soft);
    color: var(--muted);
    overflow: hidden;
  }
  .chip.on {
    background: rgba(56, 189, 248, 0.16);
    border-color: var(--accent);
    color: var(--text);
  }
  .chip-name,
  .chip-goto {
    border: none;
    border-radius: 0;
    background: transparent;
    color: inherit;
  }
  .chip-name {
    font-size: 11px;
    padding: 3px 4px 3px 9px;
  }
  .chip-goto {
    display: inline-flex;
    padding: 3px 8px 3px 4px;
    color: var(--dim);
  }
  .chip-name:hover,
  .chip-goto:hover {
    background: transparent;
  }
  .chip-goto:hover {
    color: var(--accent);
  }
  .ac-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
  }
  .ac-title {
    display: flex;
    align-items: baseline;
    gap: 10px;
  }
  .stimulus {
    color: var(--muted);
    font-size: 11px;
  }
  .phase {
    margin-top: 2px;
  }
  .toggle {
    display: flex;
    gap: 0;
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    overflow: hidden;
  }
  .toggle button {
    border: none;
    border-radius: 0;
    padding: 5px 12px;
    background: var(--panel-2);
    font-size: 11px;
  }
  .toggle button.active {
    background: var(--accent);
    color: #041820;
    font-weight: 700;
  }
  .empty {
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 6px;
    height: 320px;
    color: var(--dim);
  }
  .empty p {
    margin: 6px 0 0;
    color: var(--muted);
    font-weight: 600;
  }
  .empty span {
    font-size: 12px;
  }
</style>

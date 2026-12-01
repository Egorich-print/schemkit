<script lang="ts">
  import Icon from './Icon.svelte';
  import { fmtReading, fmtVolts } from './format';

  let {
    nodeVoltages,
    nets = [],
    onPick,
  }: {
    nodeVoltages: Record<string, number>;
    nets: string[];
    onPick?: (name: string) => void;
  } = $props();

  let sortDesc = $state(true);

  type Row = { name: string; value: number | null };

  let rows = $derived.by(() => {
    const names = nets.length ? nets : Object.keys(nodeVoltages);
    const list: Row[] = names.map((n) => ({ name: n, value: nodeVoltages[n] ?? null }));
    list.sort((a, b) => {
      const av = a.value ?? (sortDesc ? -Infinity : Infinity);
      const bv = b.value ?? (sortDesc ? -Infinity : Infinity);
      return sortDesc ? bv - av : av - bv;
    });
    return list;
  });

  let maxAbs = $derived.by(() => {
    let max = 1e-12;
    for (const row of rows) {
      if (row.value !== null && isFinite(row.value)) max = Math.max(max, Math.abs(row.value));
    }
    return max;
  });

  // `ui/src/lib/format.ts` is the single number format of the front end; these two
  // used to be local copies that disagreed with the Rust `fmt_eng` (and with each
  // other) on `1e-13` and on `0`.
  const fmt = fmtReading;
  const eng = fmtVolts;
</script>

<div class="wrap card">
  <table>
    <thead>
      <tr>
        <th class="node">Node</th>
        <th>Voltage</th>
        <th class="bar-col"></th>
        <th class="num">
          <button class="sort" onclick={() => (sortDesc = !sortDesc)}>
            {sortDesc ? '▼' : '▲'} value
          </button>
        </th>
      </tr>
    </thead>
    <tbody>
      {#each rows as r}
        <tr
          class:clickable={!!onPick && r.name !== '0'}
          onclick={() => r.name !== '0' && onPick?.(r.name)}
          onkeydown={(e) => {
            if (r.name !== '0' && (e.key === 'Enter' || e.key === ' ')) {
              e.preventDefault();
              onPick?.(r.name);
            }
          }}
          tabindex={onPick && r.name !== '0' ? 0 : -1}
          title={onPick && r.name !== '0' ? 'Show in schematic' : ''}
        >
          <td class="node mono">
            {#if onPick && r.name !== '0'}<span class="goto"><Icon name="target" size={11} /></span>{/if}
            {r.name}
          </td>
          <td class="mono">{eng(r.value)}</td>
          <td class="bar-col">
            {#if r.value === null}
              <span class="unavailable">—</span>
            {:else}
              <span
                class="bar"
                style="width: {Math.max(2, (Math.abs(r.value) / maxAbs) * 100)}%; background: {r.value < 0
                  ? '#f472b6'
                  : '#38bdf8'}"
              ></span>
            {/if}
          </td>
          <td class="num mono dim">{fmt(r.value)}</td>
        </tr>
      {/each}
    </tbody>
  </table>
</div>

<style>
  .wrap {
    overflow: hidden;
  }
  table {
    width: 100%;
    border-collapse: collapse;
    font-size: 13px;
  }
  th {
    text-align: left;
    font-size: 11px;
    letter-spacing: 0.06em;
    text-transform: uppercase;
    color: var(--dim);
    padding: 10px 14px;
    border-bottom: 1px solid var(--border-soft);
  }
  th.num {
    text-align: right;
  }
  td {
    padding: 9px 14px;
    border-bottom: 1px solid var(--border-soft);
  }
  tr:last-child td {
    border-bottom: none;
  }
  tbody tr:hover {
    background: rgba(56, 189, 248, 0.05);
  }
  tr.clickable {
    cursor: pointer;
  }
  tr.clickable:hover,
  tr.clickable:focus-visible {
    background: rgba(56, 189, 248, 0.12);
    outline: none;
  }
  .unavailable {
    color: var(--dim);
  }
  .goto {
    display: inline-flex;
    vertical-align: -1px;
    margin-right: 6px;
    color: var(--dim);
  }
  tr.clickable:hover .goto {
    color: var(--accent);
  }
  .node {
    color: var(--accent);
    font-weight: 600;
  }
  .num {
    text-align: right;
  }
  .dim {
    color: var(--dim);
    font-size: 12px;
  }
  .bar-col {
    width: 40%;
  }
  .bar {
    display: block;
    height: 7px;
    border-radius: 4px;
    opacity: 0.75;
    min-width: 2px;
  }
  .sort {
    padding: 2px 6px;
    font-size: 11px;
    text-transform: uppercase;
    background: transparent;
    border: none;
    color: var(--dim);
  }
  .sort:hover {
    color: var(--text);
    background: transparent;
  }
</style>

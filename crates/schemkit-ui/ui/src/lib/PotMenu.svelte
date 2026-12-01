<script lang="ts">
  import { parseEngineeringValue } from './api';
  import Icon from './Icon.svelte';

  let {
    name,
    value,
    wiper,
    x,
    y,
    fmt,
    onChangeValue,
    onChangeWiper,
    onClose,
  }: {
    name: string;
    value: number;
    wiper: number;
    x: number;
    y: number;
    fmt: (v: number) => string;
    onChangeValue: (ohms: number) => void;
    onChangeWiper: (w: number) => void;
    onClose: () => void;
  } = $props();

  const MIN = 1;
  const MAX = 1e8;
  const lg = (v: number) => Math.log10(Math.max(MIN, Math.min(MAX, v)));

  // log10 slider position for the total resistance
  let t = $derived(lg(value));
  let pct = $derived(Math.round(wiper * 100));

  // typed value (kept in sync when the slider/buttons change it)
  let text = $state('');
  let editing = $state(false);
  $effect(() => {
    if (!editing) text = fmt(value).replace(/\s*Ω$/, '');
  });

  async function commitText() {
    editing = false;
    try {
      const v = await parseEngineeringValue(text.replace(/[Ωω]|ohms?/gi, '').replace(',', '.'));
      if (!Number.isFinite(v) || v <= 0) throw new Error('invalid resistance');
      onChangeValue(v);
    } catch {
      text = fmt(value).replace(/\s*Ω$/, '');
    }
  }

  function nudge(factor: number) {
    onChangeValue(Math.min(MAX, Math.max(MIN, value * factor)));
  }

  function onSlide(e: Event) {
    const v = Number((e.currentTarget as HTMLInputElement).value);
    onChangeValue(Math.pow(10, v));
  }

  let box: HTMLDivElement | undefined = $state();
  $effect(() => {
    function away(ev: PointerEvent) {
      if (box && !box.contains(ev.target as Node)) onClose();
    }
    addEventListener('pointerdown', away, true);
    return () => removeEventListener('pointerdown', away, true);
  });
</script>

<div
  class="pot card fade-in"
  style="left: {x}px; top: {y}px"
  bind:this={box}
  role="dialog"
  aria-label="{name} tuning"
>
  <div class="row head">
    <span class="mono ref">{name}</span>
    <span class="kind">potentiometer</span>
    <button class="ghost icon" onclick={onClose} title="Close"><Icon name="x" size={13} /></button>
  </div>

  <div class="row">
    <span class="lbl">Resistance</span>
    <input
      class="mono val"
      bind:value={text}
      onfocus={() => (editing = true)}
      onblur={commitText}
      onkeydown={(e) => e.key === 'Enter' && (e.currentTarget as HTMLInputElement).blur()}
    />
    <span class="unit">Ω</span>
  </div>

  <div class="row btns">
    <button onclick={() => nudge(1 / 10)} title="÷10">÷10</button>
    <button onclick={() => nudge(1 / 2)} title="÷2">÷2</button>
    <button onclick={() => nudge(2)} title="×2">×2</button>
    <button onclick={() => nudge(10)} title="×10">×10</button>
  </div>

  <input
    class="slider"
    type="range"
    min={0}
    max={8}
    step="0.005"
    value={t}
    oninput={onSlide}
    aria-label="total resistance"
  />

  <div class="row">
    <span class="lbl">Wiper</span>
    <span class="mono readout">{pct} %</span>
  </div>
  <input
    class="slider wi"
    type="range"
    min={0}
    max={100}
    step="0.5"
    value={pct}
    oninput={(e) => onChangeWiper(Number((e.currentTarget as HTMLInputElement).value) / 100)}
    aria-label="wiper"
  />

  <div class="row foot">
    <button class="ghost" onclick={() => onChangeWiper(0.5)}>Wiper 50%</button>
    <span class="hint">alt+scroll = wiper · alt+shift+scroll = value</span>
  </div>
</div>

<style>
  .pot {
    position: fixed;
    z-index: 40;
    width: 288px;
    padding: 12px 14px 12px;
    display: flex;
    flex-direction: column;
    gap: 8px;
    background: var(--panel);
    border: 1px solid var(--border);
    box-shadow: 0 18px 40px rgba(0, 0, 0, 0.45);
  }
  .row {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .head .ref {
    font-weight: 700;
    color: var(--text);
  }
  .head .kind {
    font-size: 11px;
    color: var(--dim);
  }
  .head button {
    margin-left: auto;
  }
  .lbl {
    font-size: 11px;
    letter-spacing: 0.05em;
    text-transform: uppercase;
    color: var(--dim);
    flex: 1;
  }
  .val {
    width: 96px;
    text-align: right;
    padding: 5px 8px;
    font-size: 13px;
    background: var(--panel-2);
    border: 1px solid var(--border-soft);
    border-radius: var(--radius-sm);
    color: var(--text);
  }
  .val:focus {
    outline: none;
    border-color: var(--accent);
  }
  .unit {
    font-size: 12px;
    color: var(--dim);
  }
  .btns {
    gap: 6px;
  }
  .btns button {
    flex: 1;
    font-size: 11px;
    padding: 5px 0;
    background: var(--panel-2);
    border: 1px solid var(--border-soft);
    color: var(--muted);
  }
  .btns button:hover {
    border-color: var(--accent);
    color: var(--text);
  }
  .slider {
    -webkit-appearance: none;
    appearance: none;
    width: 100%;
    height: 4px;
    border-radius: 3px;
    background: linear-gradient(90deg, var(--border) 0%, var(--accent) 100%);
    outline: none;
  }
  .slider.wi {
    background: linear-gradient(90deg, var(--border) 0%, #5eead4 100%);
  }
  .slider::-webkit-slider-thumb {
    -webkit-appearance: none;
    width: 14px;
    height: 14px;
    border-radius: 50%;
    background: var(--text);
    border: 2px solid var(--accent);
    cursor: pointer;
  }
  .slider.wi::-webkit-slider-thumb {
    border-color: #5eead4;
  }
  .readout {
    font-size: 12px;
    color: var(--text);
  }
  .foot {
    justify-content: space-between;
    margin-top: 2px;
  }
  .foot button {
    font-size: 11px;
    padding: 4px 8px;
  }
  .hint {
    font-size: 10px;
    color: var(--dim);
  }
</style>

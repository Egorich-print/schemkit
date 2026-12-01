<script lang="ts">
  import { onMount } from 'svelte';
  import {
    pickFile,
    pickSavePath,
    sourceInfo,
    analyzeSource,
    exportNetlist,
    saveText,
    listDemos,
    startupPath,
    type AnalyzeOpts,
    type CircuitGraph,
    type Demo,
    type Kind,
    type Result,
  } from './lib/api';
  import Icon from './lib/Icon.svelte';
  import { fmtEng } from './lib/format';
  import NetlistEditor from './lib/NetlistEditor.svelte';
  import SchematicView from './lib/SchematicView.svelte';
  import ResultsPanel from './lib/ResultsPanel.svelte';
  import PotMenu from './lib/PotMenu.svelte';

  const DEFAULT_TEXT = `* RC low-pass filter
V1 in 0 DC 0 AC 1
R1 in out 1k
C1 out 0 10u
.end`;

  let demos = $state<Demo[]>([]);
  let activeDemo = $state<string | null>(null);
  let path = $state<string | undefined>(undefined);
  /** Last opened file, kept so you can come back after looking at an example. */
  let openedPath = $state<string | undefined>(undefined);
  let netlist = $state(DEFAULT_TEXT);
  let graph = $state<CircuitGraph | null>(null);
  let result = $state<Result | null>(null);
  let kind = $state<Kind>('ac');
  let tab = $state<'schematic' | 'results'>('schematic');
  let busy = $state(false);
  let sourceRevision = 0;
  let analysisRevision = 0;
  let error = $state('');
  let toast = $state('');
  let sidebarOpen = $state(true);
  let diagnostics = $derived(graph?.diagnostics ?? []);
  /** The deck's analyses, spelled out for the banner next to the input fields. */
  let deckDirectives = $derived.by(() => {
    const d = graph?.directives ?? {};
    const lines: string[] = [];
    if (d.tran)
      lines.push(
        `.tran ${fmtEng(d.tran.tstep, 's')} ${fmtEng(d.tran.tstop, 's')}${d.uic ? ' UIC' : ''}`,
      );
    if (d.ac)
      lines.push(`.ac ${fmtEng(d.ac.f0, 'Hz')} ${fmtEng(d.ac.f1, 'Hz')} ${d.ac.points}`);
    return lines;
  });

  // The panel's own fields are strings, because a cleared `<input type="number">`
  // binds to `null` and Tauri drops it, so an emptied field silently became the
  // back end's default (`dt = 1e-5`, `points = 120`, …) with nothing on screen
  // saying so (04-A13). A field the user emptied is now `''` — absent — and Run
  // says which field to fill instead of running on a value nobody chose.
  let dtField = $state('1e-5');
  let tstopField = $state('0.01');
  let fstartField = $state('1');
  let fstopField = $state('1e6');
  let pointsField = $state('120');
  let acIn = $state('');
  /** SPICE `UIC`: start the transient from rest instead of the DC operating point. */
  let uic = $state(false);
  /** Net whose transient trace gets a PSD row (04-B4). */
  let psdNode = $state('');

  /**
   * Parameters the run needs for this analysis and the panel has none for.
   *
   * `null`/absent from the panel is fine when the deck says what to use — the
   * back end falls back to the deck's `.tran`/`.ac` and says so in `meta.used` —
   * so this only refuses the case where a value would have to be invented.
   */
  function missingParameters(kind: Kind): string {
    const deck = graph?.directives ?? {};
    const wanted: [string, string, boolean][] =
      kind === 'tran'
        ? [
            ['dt', dtField, !!deck.tran],
            ['tstop', tstopField, !!deck.tran],
          ]
        : kind === 'ac'
          ? [
              ['f start', fstartField, !!deck.ac],
              ['f stop', fstopField, !!deck.ac],
              ['points', pointsField, !!deck.ac],
            ]
          : [];
    const missing = wanted.filter(([, value, inDeck]) => value.trim() === '' && !inDeck);
    if (missing.length === 0) return '';
    return `fill ${missing.map(([name]) => name).join(' and ')} (or add the .${
      kind === 'tran' ? 'tran' : 'ac'
    } directive to the deck)`;
  }

  /** One panel field, or `undefined` when the user cleared it. */
  function param(value: string): number | undefined {
    const text = value.trim();
    if (text === '') return undefined;
    const parsed = Number(text);
    return Number.isFinite(parsed) ? parsed : undefined;
  }

  function guessAcIn(nets: string[]): string {
    const cand = nets.filter((n) => n !== '0' && /\bin\b/i.test(n) && !/out|noise|pin/i.test(n));
    return cand[0] ?? '';
  }

  // --- Interactive tuning + search -----------------------------------------
  let overrides = $state<Record<string, number>>({});
  let wipers = $state<Record<string, number>>({});
  let switches = $state<Record<string, boolean>>({});
  let searchOpen = $state(false);
  let searchQuery = $state('');
  let focusId = $state<string | null>(null);
  let focusNet = $state<string | null>(null);
  let searchInput: HTMLInputElement | undefined = $state();
  let potTimer: ReturnType<typeof setTimeout>;

  function scheduleRun() {
    clearTimeout(potTimer);
    potTimer = setTimeout(() => void run(), 170);
  }

  /** The one number format: `ui/src/lib/format.ts`, transcribed from Rust `fmt_eng`. */
  const eng = (v: number) => fmtEng(v, 'Ω');

  /** Set a potentiometer's total resistance (ohms). */
  function setPotValue(name: string, ohms: number) {
    if (!graph) return;
    const i = graph.components.findIndex((c) => c.name === name);
    if (i < 0) return;
    const c = graph.components[i];
    const nv = Math.min(1e9, Math.max(0.1, ohms));
    overrides = { ...overrides, [name]: nv };
    graph.components[i] = { ...c, value_num: nv, value: `${eng(nv)}Ω` };
    scheduleRun();
  }

  /** Set a potentiometer's wiper position, 0 → A, 1 → B. */
  function setPotWiper(name: string, wiper: number) {
    if (!graph) return;
    const i = graph.components.findIndex((c) => c.name === name);
    if (i < 0) return;
    const c = graph.components[i];
    const w = Math.min(1, Math.max(0, wiper));
    wipers = { ...wipers, [name]: w };
    graph.components[i] = { ...c, wiper: w };
    scheduleRun();
  }

  function applyPot(name: string, factor: number) {
    if (!graph) return;
    const c = graph.components.find((x) => x.name === name);
    if (!c) return;
    setPotValue(name, (overrides[name] ?? c.value_num ?? 1000) * factor);
  }

  function applyPotWiper(name: string, factor: number) {
    if (!graph) return;
    const c = graph.components.find((x) => x.name === name);
    if (!c) return;
    setPotWiper(name, (wipers[name] ?? c.wiper ?? 0.5) * factor);
  }

  // --- Potentiometer popover ------------------------------------------------
  let potMenu = $state<{ name: string; x: number; y: number } | null>(null);
  let pot = $derived(
    potMenu && graph ? (graph.components.find((c) => c.name === potMenu!.name) ?? null) : null,
  );

  function openPotMenu(name: string, x: number, y: number) {
    const w = 288;
    const h = 292;
    potMenu = {
      name,
      x: Math.max(8, Math.min(x - 12, window.innerWidth - w - 8)),
      y: Math.max(8, Math.min(y - 12, window.innerHeight - h - 8)),
    };
  }

  function closePotMenu() {
    potMenu = null;
  }


  function toggleSwitch(name: string) {
    if (!graph) return;
    const i = graph.components.findIndex((c) => c.name === name);
    if (i < 0) return;
    const c = graph.components[i];
    const closed = !(switches[name] ?? c.closed ?? false);
    switches = { ...switches, [name]: closed };
    graph.components[i] = { ...c, closed };
    scheduleRun();
  }

  type Match = { type: 'component' | 'net'; id: string; sub: string };

  let matches = $derived.by(() => {
    const q = searchQuery.trim().toLowerCase();
    if (!q) return [] as Match[];
    const out: Match[] = [];
    for (const c of graph?.components ?? []) {
      if (`${c.name} ${c.kind} ${c.value}`.toLowerCase().includes(q)) {
        out.push({ type: 'component', id: c.name, sub: `${c.kind} · ${c.value}` });
      }
    }
    for (const n of graph?.nets ?? []) {
      if (n !== '0' && n.toLowerCase().includes(q)) out.push({ type: 'net', id: n, sub: 'net' });
    }
    return out;
  });

  /** Jump from a result (DC table / node list) to that net in the schematic. */
  function goToNet(name: string) {
    if (!name || name === '0') return;
    focusNet = name;
    focusId = null;
    tab = 'schematic';
  }

  function focusMatch(m: Match) {
    if (m.type === 'net') {
      focusNet = m.id;
      focusId = null;
    } else {
      focusId = m.id;
      focusNet = null;
    }
  }

  let matchIndex = $derived(
    matches.findIndex((m) =>
      focusNet ? m.type === 'net' && m.id === focusNet : m.type === 'component' && m.id === focusId,
    ),
  );

  let voltmap = $derived.by(() => {
    const r = result;
    if (!r) return {} as Record<string, number>;
    if (r.kind === 'dc') return r.node_voltages;
    const m: Record<string, number> = {};
    if (r.kind === 'tran') {
      for (const s of r.series) m[s.name] = s.values.length ? s.values[s.values.length - 1] : 0;
    } else {
      for (const s of r.series) {
        m[s.name] = s.magnitude.reduce((peak, value) => {
          return Number.isFinite(value) ? Math.max(peak, value) : peak;
        }, 0);
      }
    }
    return m;
  });

  /**
   * The same colour ramp carries DC volts, the last transient sample, and AC
   * peak magnitudes — and with a 1 A current stimulus a magnitude is in ohms,
   * not volts. Say which one is on screen.
   */
  let voltagesLabel = $derived.by(() => {
    const r = result;
    if (!r) return 'Net voltage';
    if (r.kind === 'dc') return 'Node voltage (V)';
    if (r.kind === 'tran') return 'Voltage at t_stop (V)';
    return r.meta.stimulus?.kind === 'current'
      ? `Peak |V| from 1 A at ${r.meta.stimulus.net} (Ω)`
      : 'Peak |V| (V)';
  });

  function openSearch() {
    searchOpen = true;
    if (focusId === null && focusNet === null && matches.length) focusMatch(matches[0]);
  }
  function closeSearch() {
    searchOpen = false;
    searchQuery = '';
    focusId = null;
    focusNet = null;
  }
  function onSearchKey(e: KeyboardEvent) {
    if (e.key === 'Escape') {
      e.preventDefault();
      closeSearch();
    } else if (e.key === 'Enter' && matches.length) {
      e.preventDefault();
      focusMatch(matches[(matchIndex + 1) % matches.length]);
    }
  }

  $effect(() => {
    if (searchOpen) searchInput?.focus();
  });

  let displayTitle = $derived(
    activeDemo
      ? (demos.find((d) => d.id === activeDemo)?.name ?? graph?.title ?? '')
      : (graph?.title ?? ''),
  );

  let toastTimer: ReturnType<typeof setTimeout>;
  function notify(msg: string) {
    toast = msg;
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => (toast = ''), 2600);
  }

  function source(): { path?: string; text?: string } {
    return path ? { path } : { text: netlist };
  }

  async function refresh() {
    const revision = ++sourceRevision;
    ++analysisRevision;
    result = null;
    graph = null;
    busy = false;
    error = '';
    try {
      const next = await sourceInfo(source());
      if (revision !== sourceRevision) return false;
      graph = next;
      acIn = guessAcIn(graph.nets);
      overrides = {};
      wipers = {};
      switches = {};
      focusId = null;
      focusNet = null;
      return true;
    } catch (e) {
      if (revision === sourceRevision) error = String(e);
      return false;
    }
  }

  async function run() {
    if (!graph) return;
    const missing = missingParameters(kind);
    if (missing) {
      // A field the user emptied is not a request to guess: the run is refused
      // before anything is sent, and the message names the field (04-A13).
      error = missing;
      return;
    }
    const revision = sourceRevision;
    const id = ++analysisRevision;
    error = '';
    busy = true;
    try {
      const opts: AnalyzeOpts =
        kind === 'tran'
          ? {
              dt: param(dtField),
              tstop: param(tstopField),
              uic,
              psdNode: psdNode || undefined,
            }
          : kind === 'ac'
            ? {
                fstart: param(fstartField),
                fstop: param(fstopField),
                points: param(pointsField),
                acIn: acIn || undefined,
              }
            : {};
      opts.overrides = { ...overrides };
      opts.wipers = { ...wipers };
      opts.switches = { ...switches };
      const next = await analyzeSource(source(), kind, opts);
      if (id === analysisRevision && revision === sourceRevision) result = next;
    } catch (e) {
      if (id === analysisRevision && revision === sourceRevision) {
        error = String(e);
        result = null;
      }
    } finally {
      if (id === analysisRevision) busy = false;
    }
  }

  async function openFile() {
    try {
      const p = await pickFile();
      if (!p) return;
      path = p;
      openedPath = p;
      activeDemo = null;
      kind = 'dc';
      tab = 'schematic';
      if (await refresh()) await run();
    } catch (e) {
      error = String(e);
    }
  }

  /** Go back to the schematic file that was opened before the examples. */
  async function reopenFile() {
    if (!openedPath) return;
    try {
      path = openedPath;
      activeDemo = null;
      kind = 'dc';
      tab = 'schematic';
      if (await refresh()) await run();
    } catch (e) {
      error = String(e);
    }
  }

  async function selectDemo(d: Demo) {
    try {
      path = undefined;
      netlist = d.text;
      kind = d.kind;
      activeDemo = d.id;
      tab = 'schematic';
      if (await refresh()) await run();
    } catch (e) {
      error = String(e);
    }
  }

  function runAndShow() {
    if (busy) return;
    tab = 'results';
    void run();
  }

  async function applyNetlist() {
    path = undefined;
    activeDemo = null;
    if (await refresh()) tab = 'schematic';
  }

  function csvCell(value: string | number): string {
    const text = String(value);
    // A net named `+3V3` / `-5V` is read as a formula by Excel / LibreOffice /
    // Sheets; quoting does not help there, so such text is prefixed with an
    // apostrophe. Same rule as the CLI's `results::csv_field`.
    const neutralised = /^[=+\-@\t\r]/.test(text) ? `'${text}` : text;
    return /[",\n\r]/.test(neutralised)
      ? `"${neutralised.replaceAll('"', '""')}"`
      : neutralised;
  }

  function csvRow(values: (string | number | null)[]): string {
    // A net the analysis did not answer for stays empty: writing 0 V would
    // report a voltage nobody measured.
    return values.map((v) => (v === null ? '' : csvCell(v))).join(',');
  }

  function buildCsv(r: Result): string {
    if (r.kind === 'dc') {
      const names = graph?.nets ?? Object.keys(r.node_voltages);
      return (
        'node,voltage_V\n' +
        names.map((n) => csvRow([n, r.node_voltages[n] ?? null])).join('\n') +
        '\n'
      );
    }
    if (r.kind === 'tran') {
      const names = r.series.filter((s) => s.name !== '0').map((s) => s.name);
      const head = csvRow(['time_s', ...names.map((n) => `V(${n})`)]);
      const body = r.t.map((t, i) =>
        csvRow([t, ...names.map((n) => r.series.find((s) => s.name === n)?.values[i] ?? null)]),
      );
      return head + '\n' + body.join('\n') + '\n';
    }
    const names = r.series.filter((s) => s.name !== '0');
    const head = csvRow(['freq_Hz', ...names.flatMap((s) => [`|V(${s.name})|`, `phase(${s.name})_deg`])]);
    const body = r.frequencies.map((f, i) =>
      csvRow([f, ...names.flatMap((s) => [s.magnitude[i], s.phase[i]])]),
    );
    return head + '\n' + body.join('\n') + '\n';
  }

  async function exportCsv() {
    if (!result) return;
    try {
      const p = await pickSavePath('results.csv');
      if (!p) return;
      await saveText(p, buildCsv(result));
      notify('CSV exported');
    } catch (e) {
      error = String(e);
    }
  }

  async function exportNetlistFile() {
    try {
      const text = await exportNetlist(source(), overrides, wipers, switches);
      const p = await pickSavePath('circuit.cir');
      if (!p) return;
      await saveText(p, text);
      notify('Netlist exported');
    } catch (e) {
      error = String(e);
    }
  }

  function onKey(e: KeyboardEvent) {
    if ((e.metaKey || e.ctrlKey) && e.key === 'Enter') {
      e.preventDefault();
      runAndShow();
    } else if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'f') {
      e.preventDefault();
      openSearch();
    } else if (e.key === 'Escape' && searchOpen) {
      closeSearch();
    } else if (e.key === 'Escape' && potMenu) {
      closePotMenu();
    }
  }

  onMount(() => {
    void (async () => {
      try {
        demos = await listDemos();
        const start = await startupPath();
        if (start) {
          path = start;
          openedPath = start;
          activeDemo = null;
          kind = 'dc';
          if (await refresh()) await run();
        } else if (demos.length) {
          await selectDemo(demos[0]);
        }
      } catch (e) {
        error = String(e);
      }
    })();
  });
</script>

<svelte:window onkeydown={onKey} />

<div class="app">
  <header class="topbar">
    <div class="brand">
      <span class="logo"><Icon name="zap" size={17} /></span>
      <span class="name">SchemKit</span>
    </div>
    <div class="file">
      <span class="dot" class:on={!!graph}></span>
      <span class="title">{displayTitle || 'no circuit'}</span>
      {#if openedPath && activeDemo}
        <button class="back-chip" onclick={reopenFile} title="Back to {openedPath}">
          <Icon name="chevron" size={12} class="rot" /> Back to schematic
        </button>
      {/if}
    </div>
    <div class="spacer"></div>
    <button class="ghost icon" title="Toggle sidebar" onclick={() => (sidebarOpen = !sidebarOpen)}>
      <Icon name="layers" />
    </button>
    <button class="ghost" onclick={exportNetlistFile} disabled={!graph}>
      <Icon name="save" /> Netlist
    </button>
    <button class="ghost" onclick={exportCsv} disabled={!result}>
      <Icon name="download" /> CSV
    </button>
    <button class="ghost" onclick={openSearch} disabled={!graph}>
      <Icon name="search" /> Find
    </button>
    <button onclick={openFile}><Icon name="folder" /> Open</button>
    <button class="primary" onclick={runAndShow} disabled={busy}>
      <Icon name="play" size={13} /> {busy ? 'Running…' : 'Run'}
    </button>
  </header>

  <div class="body">
    {#if sidebarOpen}
      <aside class="sidebar">
        <div class="side-block">
          {#if openedPath && activeDemo}
            <button class="back" onclick={reopenFile} title={openedPath}>
              <Icon name="chevron" size={13} class="rot" /> Back to {openedPath.split('/').pop()}
            </button>
          {/if}
          <div class="section-title">Examples</div>
          <div class="demos">
            {#each demos as d}
              <button
                class="demo"
                class:active={activeDemo === d.id}
                onclick={() => selectDemo(d)}
              >
                <span class="demo-name">{d.name}</span>
                <span class="demo-kind">{d.kind}</span>
              </button>
            {/each}
          </div>
        </div>

        <div class="side-block grow">
          <div class="side-head">
            <span class="section-title">Netlist</span>
            <span class="hint">⌘↵ to run</span>
          </div>
          <div class="editor-wrap">
            <NetlistEditor bind:value={netlist} disabled={!!path} />
          </div>
          <button class="apply" onclick={applyNetlist} disabled={!!path}>
            <Icon name="refresh" /> Load netlist
          </button>
        </div>
      </aside>
    {/if}

    <main class="main">
      <div class="controls">
        <div class="seg">
          <button class:active={kind === 'dc'} onclick={() => (kind = 'dc')}>DC</button>
          <button class:active={kind === 'tran'} onclick={() => (kind = 'tran')}>Transient</button>
          <button class:active={kind === 'ac'} onclick={() => (kind = 'ac')}>AC</button>
        </div>

        <div class="params">
          {#if kind === 'tran'}
            <label>dt <input type="number" bind:value={dtField} step="1e-6" /></label>
            <label>tstop <input type="number" bind:value={tstopField} step="0.001" /></label>
            <label
              class="check"
              title="Start from rest (SPICE UIC) instead of the DC operating point"
            >
              <input type="checkbox" bind:checked={uic} /> UIC
            </label>
            <label title="Power spectrum and its dB/decade slope for this net">
              PSD of
              <select bind:value={psdNode}>
                <option value="">none</option>
                {#each (graph?.nets ?? []).filter((n) => n !== '0') as n}
                  <option value={n}>{n}</option>
                {/each}
              </select>
            </label>
          {:else if kind === 'ac'}
            <label>f start <input type="number" bind:value={fstartField} /></label>
            <label>f stop <input type="number" bind:value={fstopField} /></label>
            <label>points <input type="number" bind:value={pointsField} min="2" max="2000" /></label>
            <label>
              AC in
              <select bind:value={acIn}>
                <option value="">none</option>
                {#each (graph?.nets ?? []).filter((n) => n !== '0') as n}
                  <option value={n}>{n}</option>
                {/each}
              </select>
            </label>
          {:else}
            <span class="note">Operating point — solves the non-linear network.</span>
          {/if}
        </div>

        <div class="spacer"></div>

        <div class="tabs">
          <button class:active={tab === 'schematic'} onclick={() => (tab = 'schematic')}>
            <Icon name="circuit" /> Schematic
          </button>
          <button class:active={tab === 'results'} onclick={() => (tab = 'results')}>
            <Icon name="chart" /> Results
          </button>
        </div>
      </div>

      {#if searchOpen}
        <div class="search card fade-in">
          <div class="search-row">
            <Icon name="search" size={14} />
            <input
              bind:this={searchInput}
              bind:value={searchQuery}
              placeholder="Find component (name, kind, value)…"
              onkeydown={onSearchKey}
            />
            <span class="count mono">
              {matches.length ? `${matchIndex >= 0 ? matchIndex + 1 : 1}/${matches.length}` : '0/0'}
            </span>
            <button class="ghost icon" onclick={closeSearch}><Icon name="x" size={14} /></button>
          </div>
          {#if searchQuery}
            <div class="search-list">
              {#each matches.slice(0, 60) as m}
                <button class="search-item" class:on={matchIndex >= 0 && matches[matchIndex] === m} onclick={() => focusMatch(m)}>
                  <span class="mono sname">{m.id}</span>
                  <span class="skind">{m.type === 'net' ? 'net' : m.sub.split(' · ')[0]}</span>
                  <span class="mono sval">{m.type === 'net' ? '' : m.sub.split(' · ')[1]}</span>
                </button>
              {/each}
              {#if !matches.length}
                <div class="no-match">No components match “{searchQuery}”.</div>
              {/if}
            </div>
          {/if}
        </div>
      {/if}

      {#if error}
        <div class="alert fade-in">
          <Icon name="alert" />
          <span>{error}</span>
          <button class="ghost icon" onclick={() => (error = '')}><Icon name="x" /></button>
        </div>
      {/if}

      {#if graph?.partial}
        <!-- Seam 4: the importer could not read the whole sheet. What is drawn,
             tabulated and plotted is a subset, and `parity` reports the same flag
             as a difference rather than a pass. -->
        <div class="diagnostics fade-in" role="status">
          <div class="diagnostics-title">Partially imported</div>
          <ul>
            <li>
              this sheet was only read in part; the canvas and every table below cover the parts
              that were imported, not the whole document
            </li>
          </ul>
        </div>
      {/if}

      {#if diagnostics.length}
        <div class="diagnostics fade-in" role="status">
          <div class="diagnostics-title">Import diagnostics ({diagnostics.length})</div>
          <ul>
            {#each diagnostics as diagnostic}
              <li>{diagnostic}</li>
            {/each}
          </ul>
        </div>
      {/if}

      {#if deckDirectives.length}
        <!-- 04-A14: the deck's own analyses, next to the fields that override
             them. A `.tran` line in the editor used to have no effect on the run
             and no marker saying so. -->
        <div class="diagnostics fade-in" role="status">
          <div class="diagnostics-title">From the deck</div>
          <ul>
            {#each deckDirectives as line}
              <li>{line} — a field left empty runs this value</li>
            {/each}
          </ul>
        </div>
      {/if}

      <div class="content">
        {#if tab === 'schematic'}
          <SchematicView
            {graph}
            onPotWiper={applyPotWiper}
            onPotValue={applyPot}
            onSwitch={toggleSwitch}
            onPotMenu={openPotMenu}
            query={searchQuery}
            {focusId}
            {focusNet}
            voltages={voltmap}
            {voltagesLabel}
          />
        {:else}
          <ResultsPanel {result} nets={graph?.nets ?? []} onNode={goToNet} />
        {/if}
      </div>
    </main>
  </div>

  {#if potMenu && pot}
    <PotMenu
      name={pot.name}
      value={overrides[pot.name] ?? pot.value_num ?? 1000}
      wiper={wipers[pot.name] ?? pot.wiper ?? 0.5}
      x={potMenu.x}
      y={potMenu.y}
      fmt={eng}
      onChangeValue={(v) => setPotValue(pot!.name, v)}
      onChangeWiper={(w) => setPotWiper(pot!.name, w)}
      onClose={closePotMenu}
    />
  {/if}

  <footer class="statusbar">
    <span class="pill"><Icon name="circuit" size={12} /> {graph?.components.length ?? 0} components</span>
    <span class="pill"><Icon name="cube" size={12} /> {graph?.nets.length ?? 0} nets</span>
    {#if result}
      <span class="pill"><Icon name="clock" size={12} /> {result.meta.elapsed_ms.toFixed(1)} ms</span>
    {/if}
    <div class="spacer"></div>
    {#if toast}
      <span class="toast fade-in"><Icon name="check" size={12} /> {toast}</span>
    {/if}
    <span class="muted">{path ? path.split('/').pop() : 'inline netlist'}</span>
  </footer>
</div>

<style>
  .app {
    display: grid;
    grid-template-rows: 52px 1fr 30px;
    height: 100vh;
  }

  .topbar {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 0 14px;
    border-bottom: 1px solid var(--border-soft);
    background: rgba(13, 20, 28, 0.72);
    backdrop-filter: blur(10px);
  }
  .brand {
    display: flex;
    align-items: center;
    gap: 8px;
    padding-right: 12px;
    border-right: 1px solid var(--border-soft);
    margin-right: 4px;
  }
  .logo {
    display: grid;
    place-items: center;
    width: 26px;
    height: 26px;
    border-radius: 8px;
    background: linear-gradient(150deg, var(--accent), var(--accent-2));
    color: #041820;
    box-shadow: 0 0 16px var(--accent-glow);
  }
  .name {
    font-weight: 700;
    letter-spacing: 0.02em;
  }
  .file {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
  }
  .dot {
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--dim);
  }
  .dot.on {
    background: var(--green);
    box-shadow: 0 0 8px var(--green);
  }
  .title {
    color: var(--muted);
    font-size: 13px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .spacer {
    flex: 1;
  }

  .back-chip {
    margin-left: 10px;
    display: inline-flex;
    align-items: center;
    gap: 4px;
    font-size: 11px;
    padding: 3px 9px;
    border-radius: 999px;
    background: rgba(56, 189, 248, 0.12);
    border: 1px solid rgba(56, 189, 248, 0.3);
    color: var(--accent);
  }
  .back-chip:hover {
    background: rgba(56, 189, 248, 0.2);
  }
  .back {
    display: flex;
    align-items: center;
    gap: 5px;
    width: 100%;
    margin-bottom: 10px;
    padding: 7px 9px;
    font-size: 12px;
    text-align: left;
    color: var(--accent);
    background: rgba(56, 189, 248, 0.1);
    border: 1px solid rgba(56, 189, 248, 0.28);
    border-radius: var(--radius-sm);
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .back:hover {
    background: rgba(56, 189, 248, 0.18);
  }
  .back :global(.rot) {
    transform: rotate(90deg);
    flex: none;
  }
  .body {
    display: flex;
    min-height: 0;
  }

  .sidebar {
    width: 330px;
    flex-shrink: 0;
    border-right: 1px solid var(--border-soft);
    display: flex;
    flex-direction: column;
    padding: 12px;
    gap: 12px;
    overflow: hidden;
    background: rgba(11, 16, 22, 0.4);
  }
  .side-block {
    display: flex;
    flex-direction: column;
    gap: 8px;
    min-height: 0;
  }
  .side-block.grow {
    flex: 1;
  }
  .side-head {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
  }
  .hint {
    font-size: 10.5px;
    color: var(--dim);
  }
  .demos {
    display: flex;
    flex-direction: column;
    gap: 4px;
    max-height: 220px;
    overflow: auto;
  }
  .demo {
    justify-content: space-between;
    background: var(--panel);
    border: 1px solid var(--border-soft);
    font-size: 12.5px;
    padding: 7px 10px;
    text-align: left;
  }
  .demo.active {
    border-color: var(--accent);
    background: rgba(56, 189, 248, 0.1);
  }
  .demo-name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .demo-kind {
    font-size: 10px;
    text-transform: uppercase;
    color: var(--dim);
    letter-spacing: 0.06em;
  }
  .editor-wrap {
    flex: 1;
    min-height: 160px;
  }
  .apply {
    justify-content: center;
  }

  .main {
    position: relative;
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    padding: 14px 18px 0;
    gap: 12px;
    overflow: hidden;
  }
  .search {
    position: absolute;
    top: 54px;
    right: 26px;
    width: 420px;
    max-width: calc(100% - 40px);
    padding: 10px;
    z-index: 20;
    box-shadow: 0 18px 40px rgba(0, 0, 0, 0.45);
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .search-row {
    display: flex;
    align-items: center;
    gap: 8px;
    color: var(--muted);
  }
  .search-row input {
    flex: 1;
    background: transparent;
    border: none;
    padding: 4px 2px;
    font-size: 13.5px;
  }
  .search-row input:focus {
    box-shadow: none;
  }
  .count {
    font-size: 11px;
    color: var(--dim);
    min-width: 40px;
    text-align: right;
  }
  .search-list {
    display: flex;
    flex-direction: column;
    gap: 2px;
    max-height: 260px;
    overflow: auto;
    border-top: 1px solid var(--border-soft);
    padding-top: 6px;
  }
  .search-item {
    display: grid;
    grid-template-columns: 1fr auto auto;
    gap: 10px;
    align-items: center;
    background: transparent;
    border: 1px solid transparent;
    text-align: left;
    padding: 5px 8px;
  }
  .search-item:hover {
    background: rgba(255, 255, 255, 0.04);
  }
  .search-item.on {
    background: rgba(56, 189, 248, 0.14);
    border-color: var(--accent);
  }
  .sname {
    color: var(--accent);
    font-weight: 600;
  }
  .skind {
    font-size: 11px;
    color: var(--dim);
  }
  .sval {
    font-size: 11.5px;
    color: var(--muted);
  }
  .no-match {
    font-size: 12px;
    color: var(--dim);
    padding: 6px 8px;
  }
  .controls {
    display: flex;
    align-items: center;
    gap: 16px;
    flex-wrap: wrap;
  }
  .seg {
    display: flex;
    background: var(--panel-2);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    padding: 2px;
    gap: 2px;
  }
  .seg button {
    border: none;
    background: transparent;
    padding: 6px 14px;
    border-radius: 5px;
    color: var(--muted);
    font-weight: 600;
  }
  .seg button.active {
    background: var(--panel-3);
    color: var(--text);
    box-shadow: 0 1px 0 rgba(255, 255, 255, 0.04) inset;
  }
  .params {
    display: flex;
    align-items: center;
    gap: 12px;
    flex-wrap: wrap;
  }
  .params label {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .params input {
    width: 96px;
  }
  .note {
    font-size: 12px;
    color: var(--dim);
  }
  .tabs {
    display: flex;
    gap: 4px;
  }
  .tabs button {
    background: transparent;
    border-color: transparent;
    color: var(--muted);
  }
  .tabs button.active {
    background: var(--panel-2);
    border-color: var(--border);
    color: var(--text);
  }

  .alert {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 10px 14px;
    border-radius: var(--radius);
    background: rgba(248, 113, 113, 0.1);
    border: 1px solid rgba(248, 113, 113, 0.35);
    color: #fecaca;
    font-size: 13px;
  }
  .alert span {
    flex: 1;
  }
  .diagnostics {
    padding: 9px 14px;
    border-radius: var(--radius);
    background: rgba(251, 191, 36, 0.08);
    border: 1px solid rgba(251, 191, 36, 0.3);
    color: #fde68a;
    font-size: 12px;
  }
  .diagnostics-title {
    color: var(--amber);
    font-weight: 650;
    margin-bottom: 4px;
  }
  .diagnostics ul {
    margin: 0;
    padding-left: 18px;
  }

  .content {
    flex: 1;
    min-height: 0;
    overflow: auto;
    padding-bottom: 16px;
  }

  .statusbar {
    display: flex;
    align-items: center;
    gap: 14px;
    padding: 0 14px;
    font-size: 11.5px;
    color: var(--muted);
    border-top: 1px solid var(--border-soft);
    background: rgba(13, 20, 28, 0.72);
  }
  .pill {
    display: inline-flex;
    align-items: center;
    gap: 5px;
  }
  .toast {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    color: var(--green);
  }
  .muted {
    color: var(--dim);
  }
</style>

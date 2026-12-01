<script lang="ts">
  let {
    value = $bindable(''),
    disabled = false,
  }: { value?: string; disabled?: boolean } = $props();

  let hl: HTMLElement | undefined = $state();
  let gutter: HTMLElement | undefined = $state();
  let ta: HTMLTextAreaElement | undefined = $state();

  const KEYWORDS = new Set([
    'DC',
    'AC',
    'WAVE',
    'PULSE',
    'SINE',
    'IS',
    'VT',
    'VTH',
    'KP',
    'LAMBDA',
    'GAMMA',
    'PHI',
  ]);

  function esc(s: string) {
    return s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
  }

  function highlightLine(line: string): string {
    if (line.trimStart().startsWith('*')) {
      return `<span class="c-comment">${esc(line)}</span>`;
    }
    if (line.trim() === '') return '';
    const lead = line.match(/^\s*/)![0];
    const isDirective = line.trimStart().startsWith('.');
    const toks = line.trim().split(/\s+/);
    const out = toks.map((tok, i) => {
      if (i === 0) {
        if (isDirective) return `<span class="c-directive">${esc(tok)}</span>`;
        const letter = tok[0].toUpperCase();
        return `<span class="c-ref c-${letter}">${esc(tok)}</span>`;
      }
      const eq = tok.indexOf('=');
      if (eq > 0) {
        return `<span class="c-param">${esc(tok.slice(0, eq))}</span>=<span class="c-num">${esc(
          tok.slice(eq + 1),
        )}</span>`;
      }
      if (KEYWORDS.has(tok.toUpperCase())) return `<span class="c-keyword">${esc(tok)}</span>`;
      return `<span class="c-net">${esc(tok)}</span>`;
    });
    return esc(lead) + out.join(' ');
  }

  let lines = $derived(value.split('\n').length);
  let html = $derived(value.split('\n').map(highlightLine).join('\n') + '\n');

  function onScroll() {
    if (!ta) return;
    if (hl) {
      hl.scrollTop = ta.scrollTop;
      hl.scrollLeft = ta.scrollLeft;
    }
    if (gutter) gutter.style.transform = `translateY(${-ta.scrollTop}px)`;
  }
</script>

<div class="editor" class:disabled>
  <div class="gutter"><div class="nums" bind:this={gutter}>
    {#each Array.from({ length: lines }, (_, i) => i + 1) as n}
      <div>{n}</div>
    {/each}
  </div></div>
  <pre class="hl" bind:this={hl} aria-hidden="true">{@html html}</pre>
  <textarea
    bind:this={ta}
    bind:value
    {disabled}
    onscroll={onScroll}
    spellcheck="false"
    autocomplete="off"
    autocapitalize="off"
    wrap="off"
  ></textarea>
</div>

<style>
  .editor {
    position: relative;
    height: 100%;
    min-height: 180px;
    background: #0b1219;
    border: 1px solid var(--border);
    border-radius: var(--radius);
    overflow: hidden;
    font-family: var(--mono);
    font-size: 12.5px;
    line-height: 20px;
  }
  .editor.disabled {
    opacity: 0.6;
  }
  .gutter {
    position: absolute;
    left: 0;
    top: 0;
    bottom: 0;
    width: 42px;
    overflow: hidden;
    background: #0d151d;
    border-right: 1px solid var(--border-soft);
    z-index: 2;
  }
  .nums {
    padding: 12px 0;
    color: #3f5266;
    text-align: right;
    will-change: transform;
  }
  .nums div {
    padding-right: 10px;
    height: 20px;
  }
  .hl {
    position: absolute;
    left: 42px;
    top: 0;
    right: 0;
    bottom: 0;
    margin: 0;
    padding: 12px 14px;
    overflow: hidden;
    white-space: pre;
    color: var(--text);
    pointer-events: none;
    tab-size: 4;
  }
  textarea {
    position: absolute;
    left: 42px;
    top: 0;
    right: 0;
    bottom: 0;
    margin: 0;
    padding: 12px 14px;
    border: none;
    border-radius: 0;
    background: transparent;
    color: transparent;
    caret-color: var(--accent);
    resize: none;
    overflow: auto;
    white-space: pre;
    font: inherit;
    line-height: inherit;
    tab-size: 4;
    outline: none;
  }
  textarea:focus {
    box-shadow: none;
  }
  textarea::selection {
    background: rgba(56, 189, 248, 0.28);
  }

  .hl :global(.c-ref) {
    font-weight: 700;
  }
  .hl :global(.c-R),
  .hl :global(.c-C),
  .hl :global(.c-L) {
    color: #7dd3fc;
  }
  .hl :global(.c-V),
  .hl :global(.c-I) {
    color: #34d399;
  }
  .hl :global(.c-D) {
    color: #fbbf24;
  }
  .hl :global(.c-E),
  .hl :global(.c-G),
  .hl :global(.c-F),
  .hl :global(.c-H) {
    color: #fb923c;
  }
  .hl :global(.c-M) {
    color: #f87171;
  }
  .hl :global(.c-comment) {
    color: #506072;
    font-style: italic;
  }
  .hl :global(.c-directive) {
    color: #c084fc;
  }
  .hl :global(.c-keyword) {
    color: #f0abfc;
  }
  .hl :global(.c-num) {
    color: #fca5a5;
  }
  .hl :global(.c-param) {
    color: #fcd34d;
  }
  .hl :global(.c-net) {
    color: #cbd5e1;
  }
</style>

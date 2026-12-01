export interface Pt {
  x: number;
  y: number;
}

export interface Edge {
  a: string;
  b: string;
}

/**
 * Layered (BFS from ground) circuit layout with a barycenter pass.
 *
 * Ground (`0`) is placed at the bottom; each successive BFS hop is a row above
 * it, so series chains read bottom-to-top like a ladder schematic. A couple of
 * barycenter sweeps reduce edge crossings before x positions are spread out.
 */
export function layeredLayout(
  nets: string[],
  edges: Edge[],
  W: number,
  H: number,
): Record<string, Pt> {
  const pos: Record<string, Pt> = {};
  if (nets.length === 0) return pos;

  const adj = new Map<string, Set<string>>();
  for (const n of nets) adj.set(n, new Set());
  for (const e of edges) {
    if (!adj.has(e.a) || !adj.has(e.b) || e.a === e.b) continue;
    adj.get(e.a)!.add(e.b);
    adj.get(e.b)!.add(e.a);
  }

  const root = nets.includes('0') ? '0' : nets[0];
  const level = new Map<string, number>();
  const queue: string[] = [root];
  level.set(root, 0);
  while (queue.length) {
    const n = queue.shift()!;
    const l = level.get(n)!;
    for (const m of adj.get(n) ?? []) {
      if (!level.has(m)) {
        level.set(m, l + 1);
        queue.push(m);
      }
    }
  }
  // Disconnected nets: park them one row above ground.
  for (const n of nets) {
    if (!level.has(n)) level.set(n, 1);
  }

  const maxLevel = nets.reduce((max, n) => Math.max(max, level.get(n)!), 1);
  const rows: string[][] = Array.from({ length: maxLevel + 1 }, () => []);
  for (const n of nets) rows[level.get(n)!].push(n);

  const padTop = 64;
  const padBottom = 64;
  const rowGap = (H - padTop - padBottom) / maxLevel;
  const yOf = (l: number) => H - padBottom - l * rowGap;

  const xOf = new Map<string, number>();
  for (const row of rows) {
    row.sort();
    row.forEach((n, i) => xOf.set(n, ((i + 1) / (row.length + 1)) * W));
  }

  // Barycenter sweeps: order each row by the average x of the row below.
  for (let sweep = 0; sweep < 3; sweep++) {
    const upward = sweep % 2 === 0;
    const order = upward
      ? Array.from({ length: maxLevel + 1 }, (_, i) => i + 1)
      : Array.from({ length: maxLevel + 1 }, (_, i) => maxLevel - 1 - i);
    for (const l of order) {
      if (l < 0 || l > maxLevel) continue;
      const row = rows[l];
      if (row.length < 2) continue;
      const key = new Map<string, number>();
      for (const n of row) {
        const refs = [...(adj.get(n) ?? [])].map((m) => xOf.get(m) ?? W / 2);
        key.set(n, refs.length ? refs.reduce((s, v) => s + v, 0) / refs.length : W / 2);
      }
      row.sort((p, q) => (key.get(p)! - key.get(q)!) || p.localeCompare(q));
      row.forEach((n, i) => xOf.set(n, ((i + 1) / (row.length + 1)) * W));
    }
  }

  for (const n of nets) {
    let x = xOf.get(n) ?? W / 2;
    x = Math.max(48, Math.min(W - 48, x));
    pos[n] = { x, y: yOf(level.get(n)!) };
  }
  return pos;
}

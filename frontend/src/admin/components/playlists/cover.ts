// The pattern cover of a playlist (flow rev 132): a grid of 8 × 6 tiles. Each
// tile is turned one of two ways by one bit of a scrambled playlist id. The
// scramble is a bijection, so two playlists never get the same pattern. Color
// and tile shape go round by the id (7 and 4 kinds, coprime), so the first 28
// ids also all differ in color and shape.

export const COLS = 8;
export const ROWS = 6;

/** [background, tiles, accent], all in the violet of the playlists. */
export const PALETTES = [
  ['#1d1548', '#6f56cf', '#b7a3ff'],
  ['#2a1d63', '#8f79e6', '#e2d9ff'],
  ['#131a4a', '#5068d6', '#a9bbff'],
  ['#2e1245', '#9b52c7', '#e3b0ff'],
  ['#3a1240', '#bd50ad', '#ffb3ee'],
  ['#0f2240', '#3d84c0', '#a3d6ff'],
  ['#231a38', '#7e6aa8', '#cdbdee'],
] as const;

export const MOTIFS = ['arcs', 'lines', 'triangles', 'dots'] as const;
export type Motif = (typeof MOTIFS)[number];

/** lowbias32 (C. Wellons): xorshifts and odd multiplies, so every step can be undone. */
export function mix(x: number): number {
  x ^= x >>> 16;
  x = Math.imul(x, 0x7feb352d);
  x ^= x >>> 15;
  x = Math.imul(x, 0x846ca68b);
  x ^= x >>> 16;
  return x >>> 0;
}

/** FNV-1a: only for a playlist the page knows by name alone. */
export function nameSeed(name: string): number {
  let h = 0x811c9dc5;
  for (const c of name) h = Math.imul(h ^ c.codePointAt(0)!, 0x01000193);
  return h >>> 0;
}

export interface Cover {
  colors: readonly [string, string, string];
  motif: Motif;
  /** One bit per tile, row by row: which way it is turned. */
  turns: number[];
  /** About one tile in four is in the accent color. */
  accents: boolean[];
}

export function coverOf(seed: number): Cover {
  const id = seed >>> 0;
  const a = mix(id);
  const b = mix(a ^ 0x9e3779b9);
  const turns: number[] = [];
  const accents: boolean[] = [];
  for (let i = 0; i < COLS * ROWS; i++) {
    turns.push(i < 32 ? (a >>> i) & 1 : (b >>> (i - 32)) & 1);
    accents.push((((b >>> (i % 32)) ^ (a >>> ((i * 5 + 3) % 32))) & 3) === 0);
  }
  return {
    colors: PALETTES[id % PALETTES.length],
    motif: MOTIFS[id % MOTIFS.length],
    turns,
    accents,
  };
}

const circle = (cx: number, cy: number, r: number) =>
  `M${cx - r} ${cy}a${r} ${r} 0 1 0 ${2 * r} 0a${r} ${r} 0 1 0 ${-2 * r} 0`;

/** The path of one tile at column x, row y. */
function tile(motif: Motif, x: number, y: number, turn: number): string {
  switch (motif) {
    case 'arcs':
      return turn
        ? `M${x + 0.5} ${y}A.5 .5 0 0 0 ${x + 1} ${y + 0.5}M${x} ${y + 0.5}A.5 .5 0 0 1 ${x + 0.5} ${y + 1}`
        : `M${x + 0.5} ${y}A.5 .5 0 0 1 ${x} ${y + 0.5}M${x + 1} ${y + 0.5}A.5 .5 0 0 0 ${x + 0.5} ${y + 1}`;
    case 'lines':
      return turn ? `M${x + 1} ${y}L${x} ${y + 1}` : `M${x} ${y}L${x + 1} ${y + 1}`;
    case 'triangles':
      return turn ? `M${x} ${y}H${x + 1}V${y + 1}Z` : `M${x} ${y}H${x + 1}L${x} ${y + 1}Z`;
    case 'dots':
      return circle(x + 0.5, y + 0.5, turn ? 0.18 : 0.36);
  }
}

/** Two paths: the tiles in the tile color and the ones in the accent color. */
export function coverPaths(cover: Cover): { main: string; accent: string } {
  let main = '';
  let accent = '';
  cover.turns.forEach((turn, i) => {
    const d = tile(cover.motif, i % COLS, Math.floor(i / COLS), turn);
    if (cover.accents[i]) accent += d;
    else main += d;
  });
  return { main, accent };
}

import { describe, expect, it } from 'vitest';
import {
  COLS,
  MOTIFS,
  PALETTES,
  ROWS,
  coverOf,
  coverPaths,
  nameSeed,
} from '../components/playlists/cover';

describe('playlist pattern cover', () => {
  it('never gives two playlists the same pattern', () => {
    const seen = new Set<string>();
    for (let id = 1; id <= 50_000; id++) seen.add(coverOf(id).turns.join(''));
    expect(seen.size).toBe(50_000);
  });

  it('gives the first 28 playlists 28 different color and shape pairs', () => {
    const pairs = new Set<string>();
    for (let id = 1; id <= PALETTES.length * MOTIFS.length; id++) {
      const c = coverOf(id);
      pairs.add(`${c.colors[0]} ${c.motif}`);
    }
    expect(pairs.size).toBe(28);
  });

  it('is the same for the same id and differs next door', () => {
    expect(coverOf(7)).toEqual(coverOf(7));
    const [a, b] = [coverOf(7), coverOf(8)];
    expect(a.colors).not.toEqual(b.colors);
    expect(a.motif).not.toBe(b.motif);
    // Next ids still differ in about half the tiles, not in one.
    const differ = a.turns.filter((t, i) => t !== b.turns[i]).length;
    expect(differ).toBeGreaterThan(10);
  });

  it('draws one tile per cell, about one in four in the accent color', () => {
    for (const id of [1, 2, 3, 4]) {
      const cover = coverOf(id);
      expect(cover.turns).toHaveLength(COLS * ROWS);
      const { main, accent } = coverPaths(cover);
      expect(main.length + accent.length).toBeGreaterThan(0);
    }
    const accents = Array.from({ length: 400 }, (_, id) => coverOf(id).accents)
      .flat()
      .filter(Boolean).length;
    expect(accents / (400 * COLS * ROWS)).toBeCloseTo(0.25, 1);
  });

  it('falls back to the name for a playlist known by name only', () => {
    expect(nameSeed('Dub')).toBe(nameSeed('Dub'));
    expect(nameSeed('Dub')).not.toBe(nameSeed('House'));
  });
});

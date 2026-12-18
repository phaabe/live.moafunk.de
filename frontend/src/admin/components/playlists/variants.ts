import type {
  LibraryTrack,
  Playlist,
  PlaylistLink,
  PlaylistSlot,
  PlaylistVariant,
  Use,
} from '../../api';
import { addDays, minutes, slotDays, type Block } from './weekPlan';

/**
 * Variants, links and week plan targets: the words and colors the Playlists
 * pages show for them. Pure, like weekPlan.ts.
 */

/** A variant's color: by its place in the playlist. Yellow is All tracks. */
const COLORS = ['#7ea2ff', '#ffb35c', '#ff8ad8', '#8fe3a8', '#c4a8ff', '#5ad1e6'];
export const variantColor = (p: Playlist, id: number) =>
  COLORS[
    Math.max(
      0,
      p.variants.findIndex((v) => v.id === id)
    ) % COLORS.length
  ];

/** "a", "a and b", "a, b and c"; `last` = "or" for a choice. */
export function listText(items: string[], last = 'and'): string {
  if (items.length < 2) return items.join('');
  return `${items.slice(0, -1).join(', ')} ${last} ${items[items.length - 1]}`;
}

export const variantsOf = (p: Playlist | undefined, ids: number[]): PlaylistVariant[] =>
  ids.flatMap((id) => p?.variants.find((v) => v.id === id) ?? []);

const names = (p: Playlist | undefined, ids: number[]) => variantsOf(p, ids).map((v) => v.name);

/** Variants needs one pick, random two; null = ready. */
export function pickError(target: PlaylistSlot['target'], picked: number): string | null {
  if (target === 'variants' && !picked) return 'Pick a variant.';
  if (target === 'random' && picked < 2) return 'Pick at least 2 variants to pick from.';
  return null;
}

/** A week plan entry in the playlist's list: "Whole playlist", "Late night + Peak time", "Random: Late night or Warm-up". */
export function targetText(slot: PlaylistSlot, p: Playlist | undefined): string {
  if (slot.target === 'variants') return names(p, slot.variant_ids).join(' + ');
  if (slot.target === 'random') return `Random: ${listText(names(p, slot.variant_ids), 'or')}`;
  return 'Whole playlist';
}

/** The Berlin date the window of a planned block starts on: a time after midnight began the day before. */
export function blockStart(b: Block, monday: string): string {
  const date = addDays(monday, b.day);
  if (!b.slot) return date;
  const { start, end } = b.slot;
  const passesMidnight = minutes(end) <= minutes(start);
  return passesMidnight && b.from < minutes(start) ? addDays(date, -1) : date;
}

/** The variant picked for the time that starts on `date`, if the pick is made. */
export function pickOf(slot: PlaylistSlot, p: Playlist | undefined, date: string) {
  const id = slot.picks?.[date];
  return id === undefined ? undefined : p?.variants.find((v) => v.id === id);
}

/** A block of the week: "Dub", "Dub · Late night + Peak time", "Dub · random: Late night" or, before the pick, "Dub · random". */
export function slotLabel(slot: PlaylistSlot, p: Playlist | undefined, date?: string): string {
  const name = p?.name ?? '';
  if (slot.target === 'variants') return `${name} · ${names(p, slot.variant_ids).join(' + ')}`;
  if (slot.target === 'random') {
    const pick = date ? pickOf(slot, p, date) : undefined;
    return pick ? `${name} · random: ${pick.name}` : `${name} · random`;
  }
  return name;
}

/** The links of other playlists that include `p` or one of its variants. */
export function linksInto(p: Playlist, all: Playlist[]): { by: Playlist; link: PlaylistLink }[] {
  return all.flatMap((by) =>
    by.links.filter((l) => l.source_playlist_id === p.id).map((link) => ({ by, link }))
  );
}

/** True = `from` is `target` or includes it through links. */
export function includes(from: number, target: number, all: Playlist[]): boolean {
  const todo = [from];
  const seen = new Set<number>();
  while (todo.length) {
    const at = todo.pop()!;
    if (at === target) return true;
    if (seen.has(at)) continue;
    seen.add(at);
    todo.push(...(all.find((p) => p.id === at)?.links.map((l) => l.source_playlist_id) ?? []));
  }
  return false;
}

const when = (s: PlaylistSlot) => `${slotDays(s)} ${s.start}–${s.end}`;

/** What uses a variant, from the week plan, the links and the standard: kinds as the server's 409. */
export function variantUses(
  v: PlaylistVariant,
  all: Playlist[],
  slots: PlaylistSlot[],
  standard: number[]
): Use[] {
  const using = slots.filter((s) => s.variant_ids.includes(v.id));
  return [
    ...using.map(
      (s): Use => ({
        kind: s.target === 'random' ? 'random' : 'time',
        name: `Week plan ${when(s)}`,
      })
    ),
    ...(standard.includes(v.id) ? [{ kind: 'standard', name: 'Standard' } as Use] : []),
    ...all
      .filter((p) => p.links.some((l) => l.source_variant_id === v.id))
      .map((p): Use => ({ kind: 'link', name: p.name })),
  ];
}

/**
 * Why a variant can't be deleted; null = nothing uses it.
 * "It plays Fr 20:00–00:00, is in the random pool of Do 12:00–16:00, and Groove links it."
 */
export function usesText(uses: Use[]): string | null {
  const of = (kind: Use['kind']) =>
    uses.filter((u) => u.kind === kind).map((u) => u.name.replace(/^Week plan /, ''));
  const [plays, pools, linkers] = [of('time'), of('random'), of('link')];
  const verbs = [
    plays.length && `plays ${listText(plays)}`,
    pools.length && `is in the random pool of ${listText(pools)}`,
    of('standard').length && 'plays in the empty hours',
  ].filter((x): x is string => !!x);
  const linked =
    linkers.length && `${listText(linkers)} ${linkers.length === 1 ? 'links' : 'link'} it`;
  if (!verbs.length && !linked) return null;
  if (!verbs.length) return `${linked}.`;
  const parts = linked ? [...verbs, linked] : verbs;
  // "a, b, and c": the last part may have its own subject.
  const text =
    parts.length > 2
      ? `${parts.slice(0, -1).join(', ')}, and ${parts.at(-1)}`
      : parts.join(' and ');
  return `It ${text}.`;
}

/** Where a library track is used: "Dub · Late night + Warm-up", "Groove". */
export const usedInNames = (t: LibraryTrack) =>
  t.used_in.map((u) =>
    u.variants.length ? `${u.playlist} · ${u.variants.join(' + ')}` : u.playlist
  );

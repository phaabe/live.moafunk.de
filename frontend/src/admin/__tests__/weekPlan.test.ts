import { describe, expect, it } from 'vitest';
import type { Playlist, PlaylistSlot } from '../api';
import {
  berlinNow,
  blockTime,
  lengthText,
  mondayOf,
  planAt,
  playsLine,
  playsTimes,
  slotRepeats,
  takenBy,
  weekBlocks,
} from '../components/playlists/weekPlan';

const MONDAY = '2026-12-14';
const slot = (id: number, playlist_id: number, days: number[], start: string, end: string) =>
  ({ id, playlist_id, days, start, end, week: null, cut: false }) as PlaylistSlot;
const playlist = (id: number, name: string, extra: Partial<Playlist> = {}) =>
  ({ id, name, tracks: 5, standard: false, ...extra }) as Playlist;

const DUB = playlist(1, 'Dub');
const HOUSE = playlist(2, 'House', { standard: true });
const at = (day: number, time: string) => {
  const [h, m] = time.split(':').map(Number);
  return { date: `2026-12-${13 + day}`, minute: (day - 1) * 1440 + h * 60 + m };
};
/** "plan 18:00–22:00" per block of a day. */
const day = (blocks: ReturnType<typeof weekBlocks>, i: number) =>
  blocks[i].map((b) => `${b.kind} ${blockTime(b)}`);

describe('weekPlan', () => {
  it('knows the week and the clock in Berlin', () => {
    expect(mondayOf('2026-12-16')).toBe(MONDAY);
    expect(mondayOf(MONDAY)).toBe(MONDAY);
    expect(mondayOf('2026-12-20')).toBe(MONDAY);
    // 23:30 UTC on Sunday is Monday 00:30 in Berlin.
    expect(berlinNow(Date.parse('2026-12-13T23:30:00Z'))).toEqual({ date: MONDAY, minute: 30 });
  });

  it('fills every day without gaps and shows a time after midnight on both days', () => {
    const week = weekBlocks(
      MONDAY,
      [slot(1, 1, [3], '18:00', '22:00'), slot(2, 1, [7], '22:00', '02:00')],
      []
    );
    expect(day(week, 1)).toEqual(['standard 00:00–00:00']);
    expect(day(week, 2)).toEqual([
      'standard 00:00–18:00',
      'plan 18:00–22:00',
      'standard 22:00–00:00',
    ]);
    // Sunday night goes on in the first hours of Monday.
    expect(day(week, 6)).toEqual(['standard 00:00–22:00', 'plan 22:00–00:00']);
    expect(day(week, 0)).toEqual(['plan 00:00–02:00', 'standard 02:00–00:00']);
  });

  it('plans a time for one week only in that week', () => {
    const once = { ...slot(1, 1, [7], '23:00', '01:00'), week: MONDAY };
    expect(day(weekBlocks(MONDAY, [once], []), 6)).toEqual([
      'standard 00:00–23:00',
      'plan 23:00–00:00',
    ]);
    expect(day(weekBlocks('2026-12-21', [once], []), 0)).toEqual([
      'plan 00:00–01:00',
      'standard 01:00–00:00',
    ]);
    expect(day(weekBlocks('2026-12-21', [once], []), 6)).toEqual(['standard 00:00–00:00']);
  });

  it('puts a booked show first: the playlist goes on after it', () => {
    const shows = [
      { date: '2026-12-16', start_time: '19:00', end_time: '20:00', name: 'WLB' },
      { date: '2026-12-13', start_time: '23:00', end_time: '01:00', name: 'Night' },
    ];
    const week = weekBlocks(MONDAY, [slot(1, 1, [3], '18:00', '22:00')], shows);
    expect(day(week, 2)).toEqual([
      'standard 00:00–18:00',
      'plan 18:00–19:00',
      'show 19:00–20:00',
      'plan 20:00–22:00',
      'standard 22:00–00:00',
    ]);
    expect(day(week, 0)).toEqual(['show 00:00–01:00', 'standard 01:00–00:00']);
  });

  it('says what plays now and which playlist is next', () => {
    const slots = [slot(1, 1, [3], '18:00', '22:00'), slot(2, 1, [1], '00:00', '08:00')];
    const now = planAt(at(3, '20:24'), slots, [DUB, HOUSE]);
    expect(now.playlist?.name).toBe('Dub');
    expect(now.next).toEqual({ playlist: HOUSE, from: '22:00' });
    expect(planAt(at(3, '23:00'), slots, [DUB, HOUSE])).toEqual({ playlist: HOUSE, next: null });
    // Sunday evening looks into the next week.
    expect(planAt(at(7, '20:00'), slots, [DUB, HOUSE]).next).toEqual({
      playlist: DUB,
      from: '00:00',
    });
    // A playlist without tracks is skipped.
    const empty = planAt(at(3, '20:24'), slots, [{ ...DUB, tracks: 0 }, HOUSE]);
    expect(empty).toEqual({ playlist: HOUSE, next: null });
    expect(planAt(at(3, '20:24'), slots, [])).toEqual({ playlist: null, next: null });
  });

  it('finds times that overlap, also over midnight and over the end of the week', () => {
    const slots = [slot(1, 1, [3], '18:00', '22:00'), slot(2, 2, [7], '22:00', '02:00')];
    const free = (d: PlaylistSlot) => takenBy(d, slots)?.when ?? null;
    expect(free(slot(0, 2, [2, 3], '21:00', '23:00'))).toBe('Mi 18:00–22:00');
    expect(free(slot(0, 2, [3], '22:00', '23:00'))).toBeNull();
    expect(free(slot(0, 1, [1], '01:00', '03:00'))).toBe('So 22:00–02:00');
    expect(free(slot(0, 1, [2], '20:00', '20:00'))).toBe('Mi 18:00–22:00');
    // Itself does not count, and two single weeks only clash when they touch.
    expect(free(slot(1, 1, [3], '17:00', '23:00'))).toBeNull();
    const once = (week: string) => ({ ...slot(9, 1, [4], '10:00', '12:00'), week });
    expect(takenBy({ ...once(MONDAY), id: 0 }, [once(MONDAY)])?.when).toBe('Do 10:00–12:00');
    expect(takenBy({ ...once(MONDAY), id: 0 }, [once('2026-12-21')])).toBeNull();
  });

  it('writes the texts of the cards', () => {
    const slots = [slot(2, 1, [5], '20:00', '00:00'), slot(1, 1, [3], '18:00', '22:00')];
    expect(playsLine(DUB, slots)).toBe('Mi 18:00, Fr 20:00');
    expect(playsTimes(DUB, slots)).toEqual(['Mi 18:00–22:00', 'Fr 20:00–00:00']);
    expect(playsLine(DUB, [slot(3, 1, [1, 2, 3, 4, 5, 6, 7], '00:00', '08:00')])).toBe(
      'Every day 00:00'
    );
    expect(playsLine(HOUSE, slots)).toBe('When nothing is planned');
    expect(playsLine(DUB, [])).toBe('Not planned');
    expect(slotRepeats({ ...slots[0], week: MONDAY })).toBe('Only once, week of Mo 14.12.');
    expect([56, 59.7, 2880, 7500, 7199].map(lengthText)).toEqual([
      '56 s',
      '1 min',
      '48 min',
      '2 h 05 min',
      '2 h 00 min',
    ]);
  });
});

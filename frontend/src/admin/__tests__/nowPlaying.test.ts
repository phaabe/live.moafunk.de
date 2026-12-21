import { describe, expect, it } from 'vitest';
import type { StreamStatus, UpcomingEpisode, WeekRerun } from '../api';
import { RERUN_USER, nowPlaying, type NowInput } from '../nowPlaying';

// Fr 23.10.2026, 18:42:10 in Berlin.
const NOW = Date.parse('2026-10-23T16:42:10Z');

const ep = (date: string, start: string, end: string, show = 'Brunchtime'): UpcomingEpisode => ({
  id: 1,
  title: `${show} #31`,
  date,
  start_time: start,
  end_time: end,
  show_name: show,
  series_slug: show.toLowerCase(),
  host_username: 'lena',
  hosts: ['lena', 'jonas'],
  mode: 'live',
  mode_label: 'Live',
});

const rerun: WeekRerun = {
  id: 7,
  number: 1,
  starts_at: '2026-10-23T16:00:00Z',
  ends_at: '2026-10-23T18:00:00Z',
  date: '2026-10-23',
  start_time: '18:00',
  end_time: '20:00',
  state: 'planned',
  kind: 'day',
  set_by_host: false,
  reason: null,
  show_id: 1,
  total: 2,
  name: 'Brunchtime',
  title: 'Brunchtime #31',
  mine: false,
  first: {
    date: '2026-10-18',
    start_time: '12:00',
    end_time: '14:00',
    mode: 'live',
    mode_label: 'Live',
  },
};

const at = (status: StreamStatus, more: Partial<NowInput> = {}) =>
  nowPlaying({ status, upcoming: [], reruns: [], trackStart: NOW, now: NOW, ...more });

describe('nowPlaying', () => {
  it('names the live show, its hosts and its time', () => {
    const v = at({ active: true }, { upcoming: [ep('2026-10-23', '18:00', '20:00')] });
    expect(v).toMatchObject({
      kind: 'live',
      tag: 'On air',
      title: 'Brunchtime',
      short: '0:42',
      when: '18:00–20:00',
      sub: 'lena, jonas',
      progress: { percent: 35, left: '0:42 on air', right: '1:17 left' },
      listen: true,
    });
  });

  it('says Live on moafunk when no episode airs now', () => {
    const v = at({ active: true }, { upcoming: [ep('2026-10-25', '12:00', '14:00')] });
    expect(v).toMatchObject({ kind: 'live', title: 'Live on moafunk', progress: null });
  });

  it('names a rerun by its Show and its first air date', () => {
    const v = at({ active: true, user: RERUN_USER }, { reruns: [rerun] });
    expect(v).toMatchObject({
      kind: 'rerun',
      tag: 'Replay',
      title: 'Brunchtime',
      short: 'So 18.10.',
      sub: 'Replay of So 18.10.',
      when: '18:00–20:00',
      progress: { left: '0:42 on air', right: '1:17 left' },
    });
    // A live show's episode at the same time does not count while a rerun streams.
    expect(at({ active: true, user: RERUN_USER }).title).toBe('Replay');
  });

  it('shows the playlist track, its time and the next track', () => {
    const v = at(
      {
        active: false,
        playlist: {
          state: 'ok',
          title: 'Night Drive',
          artist: 'Kaito Mura',
          playlist: 'Dub',
          elapsed: 130,
          duration: 340,
          next: { title: 'Lost Signal', artist: 'Ana Rêve' },
        },
      },
      { trackStart: NOW - 130_000 }
    );
    expect(v).toMatchObject({
      kind: 'playlist',
      title: 'Night Drive',
      short: 'Kaito Mura',
      when: 'Dub',
      progress: { percent: 38, left: '2:10', right: '5:40' },
      next: 'Next track: Lost Signal – Ana Rêve',
    });
  });

  it('shows the backup track when the playlists are down', () => {
    expect(at({ active: false, playlist: { state: 'down' } })).toMatchObject({
      kind: 'down',
      tag: 'Backup track',
      short: 'Playlists down',
      listen: true,
    });
  });

  it('says off air with the next start, and offers no Listen', () => {
    const upcoming = [
      ep('2026-10-30', '18:00', '20:00', 'Dub Kitchen'),
      ep('2026-10-25', '12:00', '14:00'),
    ];
    expect(at({ active: false }, { upcoming })).toMatchObject({
      kind: 'off',
      tag: 'Off air',
      short: 'next So 12:00',
      next: 'Next: Brunchtime · So 12:00',
      listen: false,
    });
    expect(at({ active: false })).toMatchObject({ kind: 'off', short: '', next: '' });
  });
});

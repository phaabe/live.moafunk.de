import type { InjectionKey } from 'vue';
import type { ShowDetail } from '../../api';
import type { SoundcheckStep, SoundcheckStepState } from '../../composables';
import { fmtClock } from '../../composables/useShowClocks';
import { setLength } from '../../episodeRow';
import { inSlot, slotState, type SlotReading } from '../../promotion';
import {
  airedSecs,
  berlinTime,
  elapsed,
  episodeTimes,
  timeRange,
  untilStart,
  type EpisodePhase,
} from './phase';
import type { RecordingPill } from './useEpisode';

/**
 * The four tab tiles of the episode page (#1052, icon draft): one icon per
 * item and a small badge for its status. Every status has its own badge
 * shape, so it does not rest on colour alone.
 */
/** Provided by the episode page: its cards are tab content, so they never fold on phones. */
export const EPISODE_TABS: InjectionKey<boolean> = Symbol('episodeTabs');

export type Badge =
  | 'todo' // not set up
  | 'sched' // scheduled
  | 'approve' // needs approval
  | 'lock' // waits for the public track, or a private track
  | 'ok' // sent, passed, ready, public
  | 'fail' // failed
  | 'off' // cancelled, skipped, turned off
  | 'run' // running, processing
  | 'warn' // plays, not measured
  | 'wait' // not yet
  | 'rec'; // recording

/** Badge glyphs (24 px grid); `fill` draws a dot instead of a line. */
export const BADGE: Record<Badge, { d: string; fill?: boolean }> = {
  todo: { d: 'M12 6v12M6 12h12' },
  sched: { d: 'M12 6v6l4 2' },
  approve: { d: 'M7 4h10l-5 8 5 8H7l5-8z' },
  lock: { d: 'M7 11h10v9H7zM9 11V8a3 3 0 0 1 6 0v3' },
  ok: { d: 'M20 6L9 17l-5-5' },
  fail: { d: 'M7 7l10 10M17 7L7 17' },
  off: { d: 'M7 17L17 7' },
  run: { d: 'M12 4a8 8 0 1 1-8 8' },
  warn: { d: 'M12 6v7M12 17.5v.5' },
  wait: { d: '' },
  rec: { d: 'M12 8a4 4 0 1 0 0 8a4 4 0 1 0 0-8z', fill: true },
};

export type TabIcon =
  | 'megaphone'
  | 'story'
  | 'postPlay'
  | 'music'
  | 'mic'
  | 'server'
  | 'returnFeed'
  | 'cloud'
  | 'soundcloud';

export interface TabItem {
  icon: TabIcon;
  badge: Badge;
  /** "Pre-announcement: Scheduled · Fr 23.10. · 18:00", for the screen reader and the tooltip. */
  label: string;
}

const SOCIAL = [
  { slot: 'pre', icon: 'megaphone', name: 'Pre-announcement' },
  { slot: 'onair', icon: 'story', name: 'On-air story' },
  { slot: 'post', icon: 'postPlay', name: 'Post-announcement' },
] as const;

/** One icon per Instagram slot. */
export function socialItems(list: SlotReading[], trackPublic: boolean): TabItem[] {
  return SOCIAL.map(({ slot, icon, name }) => {
    const a = inSlot(list, slot);
    let badge: Badge;
    if (!a) badge = list.some((x) => x.slot === slot && x.state === 'cancelled') ? 'off' : 'todo';
    // Not set up, or set up with no time booked: the host has a step to do.
    else if (a.state === 'draft' || a.state === 'waiting_soundcloud') badge = 'todo';
    else if (a.state === 'sent') badge = 'ok';
    else if (a.state === 'failed') badge = 'fail';
    else if (a.state === 'pending_approval') badge = 'approve';
    else if (slot === 'post' && !trackPublic) badge = 'lock';
    else badge = 'sched';
    return { icon, badge, label: `${name}: ${slotState(list, slot, trackPublic)}` };
  });
}

const TESTS = [
  { id: 'music', icon: 'music', name: 'Music' },
  { id: 'mic', icon: 'mic', name: 'Mic' },
  { id: 'server', icon: 'server', name: 'Server' },
  { id: 'return', icon: 'returnFeed', name: 'Return feed' },
] as const;

const TEST_BADGE: Record<SoundcheckStepState, Badge> = {
  pending: 'wait',
  running: 'run',
  ok: 'ok',
  warn: 'warn',
  fail: 'fail',
  skipped: 'off',
};

/**
 * One icon per soundcheck test. The live results come from the Studio while
 * it is open on this page; otherwise only "passed in this tab" is known (the
 * Studio does not save its result). A pre-recorded episode has its set instead.
 */
export function soundcheckItems(
  show: ShowDetail,
  phase: EpisodePhase,
  tested: boolean,
  checks: SoundcheckStep[] | null
): TabItem[] {
  if (show.stream_mode === 'prerecorded') {
    return show.prerecorded_filename
      ? [{ icon: 'music', badge: 'ok', label: `Set: uploaded · ${show.prerecorded_filename}` }]
      : [{ icon: 'music', badge: 'todo', label: 'Set: no file yet' }];
  }
  return TESTS.map(({ id, icon, name }) => {
    const step = checks?.find((s) => s.id === id);
    if (step) return { icon, badge: TEST_BADGE[step.state], label: `${name}: ${step.detail}` };
    if (tested) return { icon, badge: 'ok', label: `${name}: Passed` };
    const word = phase === 'pre' ? 'Not checked yet' : 'No result in this browser';
    return { icon, badge: 'wait', label: `${name}: ${word}` };
  });
}

/** The recording and the SoundCloud track. */
export function recordingItems(
  show: ShowDetail,
  phase: EpisodePhase,
  recording: RecordingPill,
  onAir: boolean,
  soundcloudOff: boolean
): TabItem[] {
  let rec: TabItem;
  if (show.stream_mode === 'prerecorded') {
    rec = show.prerecorded_filename
      ? { icon: 'cloud', badge: 'ok', label: 'Recording: the set is ready' }
      : { icon: 'cloud', badge: 'todo', label: 'Recording: no set yet' };
  } else if (onAir) {
    rec = { icon: 'cloud', badge: 'rec', label: 'Recording: on air' };
  } else if (phase !== 'post') {
    rec = { icon: 'cloud', badge: 'wait', label: 'Recording: not started' };
  } else if (recording.state === 'ok') {
    rec = { icon: 'cloud', badge: 'ok', label: 'Recording: ready' };
  } else if (recording.state === 'processing') {
    rec = { icon: 'cloud', badge: 'run', label: 'Recording: processing' };
  } else {
    rec = { icon: 'cloud', badge: 'fail', label: 'Recording: no usable recording' };
  }
  let sc: TabItem;
  if (soundcloudOff) sc = { icon: 'soundcloud', badge: 'off', label: 'SoundCloud: turned off' };
  else if (show.soundcloud_public)
    sc = { icon: 'soundcloud', badge: 'ok', label: 'SoundCloud: public track' };
  else if (show.soundcloud_url)
    sc = { icon: 'soundcloud', badge: 'lock', label: 'SoundCloud: private track' };
  else sc = { icon: 'soundcloud', badge: 'wait', label: 'SoundCloud: no track yet' };
  return [rec, sc];
}

export interface TabClock {
  /** pre: countdown, live: on air, post: aired. */
  kind: 'pre' | 'live' | 'post';
  clock: string;
  sub: string;
  /** Live: the show's progress from the stream start to the slot end. */
  progress?: { fill: number; from: string; to: string };
}

/**
 * On air: the countdown to the start, the show's progress while on air, then
 * the aired length. On air has no clock (flow rev 116): the live panel's clock
 * is the only one. The progress runs from `since` (when the stream started;
 * the slot start when unknown, as for a pre-recorded show) to the slot end.
 */
export function showClock(
  show: ShowDetail,
  phase: EpisodePhase,
  now: number,
  onAir: boolean,
  since: number | null = null
): TabClock {
  if (phase === 'post') {
    const aired = airedSecs(show);
    return { kind: 'post', clock: aired ? setLength(aired) : 'Over', sub: timeRange(show) };
  }
  if (onAir) {
    const { startMs, endMs } = episodeTimes(show);
    const fromMs = since ?? startMs;
    if (fromMs === null || endMs === null) return { kind: 'live', clock: '', sub: '' };
    // Live past the slot end, or started after it: full.
    const part = endMs > fromMs ? (now - fromMs) / (endMs - fromMs) : 1;
    const fill = Math.round(Math.min(Math.max(part, 0), 1) * 100);
    return {
      kind: 'live',
      clock: '',
      sub: '',
      progress: { fill, from: berlinTime(fromMs), to: berlinTime(endMs) },
    };
  }
  const { startMs } = episodeTimes(show);
  if (startMs === null) return { kind: 'pre', clock: '', sub: '' };
  // The start passed, nobody is live: the time since the start, as the On air card says it.
  if (phase === 'live')
    return { kind: 'pre', clock: elapsed(show, now).clock, sub: 'not on air yet' };
  const left = startMs - now;
  const clock = left < 24 * 60 * 60 * 1000 ? fmtClock(left) : untilStart(show, now);
  return { kind: 'pre', clock, sub: show.start_time ? `until ${show.start_time}` : '' };
}

import { nextDayDateStr } from '@admin/showTime';
import type { UploadQualityMode } from '@admin/composables';

/** "00:42:10": time on air. */
export function formatHms(totalSeconds: number): string {
  const total = Math.max(0, Math.floor(totalSeconds));
  const parts = [Math.floor(total / 3600), Math.floor((total % 3600) / 60), total % 60];
  return parts.map((n) => String(n).padStart(2, '0')).join(':');
}

/** "1:17:50", or "4:12" under an hour: time left in the slot. */
export function formatLeft(totalSeconds: number): string {
  const total = Math.max(0, Math.floor(totalSeconds));
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = String(total % 60).padStart(2, '0');
  return h > 0 ? `${h}:${String(m).padStart(2, '0')}:${s}` : `${m}:${s}`;
}

/** "12:42": a wall-clock time of this browser, 24 h. */
export function formatClockTime(ms: number): string {
  return new Date(ms).toLocaleTimeString('en-GB', { hour: '2-digit', minute: '2-digit' });
}

/** The Connection verdict, in the flow's words (row "Connection | stable"). */
export type ConnectionVerdict = 'stable' | 'tight' | 'too slow' | 'reconnecting…' | 'lost';

/** The status bar warns this long before the slot ends. */
export const ENDING_SOON_S = 5 * 60;

export interface SlotSchedule {
  date: string;
  start_time?: string;
  end_time?: string;
}

/**
 * The episode's slot as instants. An end time at or before the start time is
 * on the next day. The slot end never cuts a live show: only End Episode does.
 */
export function slotWindow(
  show: SlotSchedule | undefined,
  toUtc: (date: string, time: string) => Date
): { start: Date | null; end: Date | null } {
  if (!show?.date) return { start: null, end: null };
  try {
    const start = show.start_time ? toUtc(show.date, show.start_time) : null;
    if (!show.end_time) return { start, end: null };
    const overnight = !!show.start_time && show.end_time <= show.start_time;
    const end = toUtc(overnight ? nextDayDateStr(show.date) : show.date, show.end_time);
    return { start, end };
  } catch {
    return { start: null, end: null };
  }
}

// ─── The live panel's values (LivePanel.vue) ────────────────────────────────
// The host's live tab fills them from the live session; the episode page,
// read-only, from what the host's browser saved (or nothing before the show).

/** The status bar. `badge`: on air now, not on air (before the show), or aired. */
export interface PanelBar {
  badge: 'live' | 'off' | 'aired';
  /** "00:42:10" */
  clock: string;
  rec: boolean;
  screenOn: boolean;
  title: string;
  /** "12:00–14:00" */
  slot: string;
  /** "ends in 4:12", or '' */
  left: string;
  soon: boolean;
  progress: number | null;
  alert: { chip: string; text: string } | null;
}

/** The show's waveform: values since going live, ten a second, 0..1. */
export interface ShowWave {
  peak: number[];
  loud: number[];
  /** The sent audio hit the top and crunched. */
  clip: boolean[];
}

export const WAVE_PER_SECOND = 10;

/** One column of the drawn waveform; null: not reached yet. */
export type WaveColumn = { peak: number; loud: number; clip: boolean } | null;

/**
 * Folds `span` values of the waveform into `n` columns: the loudest peak,
 * the mean loudness, and clipped if any value in it clipped.
 */
export function waveColumns(wave: ShowWave, n: number, span: number): WaveColumn[] {
  const out: WaveColumn[] = [];
  for (let i = 0; i < n; i++) {
    const a = Math.floor((i * span) / n);
    const b = Math.min(wave.peak.length, Math.max(a + 1, Math.floor(((i + 1) * span) / n)));
    if (a >= b) {
      out.push(null);
      continue;
    }
    let peak = 0;
    let loud = 0;
    let clip = false;
    for (let k = a; k < b; k++) {
      peak = Math.max(peak, wave.peak[k]);
      loud += wave.loud[k];
      clip ||= wave.clip[k];
    }
    out.push({ peak, loud: loud / (b - a), clip });
  }
  return out;
}

/** The Audio card. A null stream: no meter (another browser, or after the show). */
export interface PanelAudio {
  stream: MediaStream | null;
  analyser: AnalyserNode | null;
  inputLabel: string;
  inputGone: boolean;
  picker: boolean;
  gain: number;
  /** The public stream to monitor; '' hides "What listeners hear". */
  monitorSrc: string;
}

/** The Connection card; `connection` null: nothing measured. */
export interface PanelLink {
  connection: ConnectionVerdict | null;
  uploadKbps: number;
  bufferSeconds: number;
  rttMs: number | null;
  history: number[];
  targetKbps: number;
  quality: UploadQualityMode;
  lastStep: { from: number; to: number; at: number } | null;
}

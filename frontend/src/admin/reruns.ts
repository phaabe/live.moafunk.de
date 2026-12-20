import type { Rerun, RerunBrief, RerunKind, RerunState } from './api';
import { episodeDay } from './episodeRow';

/** "Mo 26.10. 13:00" */
export const rerunAt = (r: { date: string; start_time: string }) =>
  `${episodeDay(r.date)} ${r.start_time}`;

export interface RerunLine {
  /** "Reruns", "Aired again" or "No reruns · no recording". */
  lead: string;
  /** "Mo 26.10. 13:00", a missed one "Mi 09.12. 00:00 missed". */
  parts: { text: string; missed: boolean; aired: boolean }[];
}

/** The rerun line of an episode row (flow rev 124); null without reruns. */
export function rerunLine(reruns: RerunBrief[] | undefined): RerunLine | null {
  if (!reruns?.length) return null;
  if (reruns.every((r) => r.state === 'missed' && r.reason === 'no_file'))
    return { lead: 'No reruns · no recording', parts: [] };
  const played = reruns.every((r) => r.state === 'aired' || r.state === 'missed');
  return {
    lead: played ? 'Aired again' : 'Reruns',
    parts: reruns.map((r) => {
      const missed = r.state === 'missed';
      return {
        text: missed ? `${rerunAt(r)} missed` : rerunAt(r),
        missed,
        aired: r.state === 'aired',
      };
    }),
  };
}

/** The line as text after a "Reruns" label: the Reruns box and the fact row. */
export function rerunText(reruns: RerunBrief[] | undefined): string {
  const line = rerunLine(reruns);
  if (!line) return 'None planned';
  const times = line.parts.map((p) => p.text).join(' · ');
  return line.lead === 'Reruns' ? times : [line.lead, times].filter(Boolean).join(' ');
}

export const STATE_LABEL: Record<RerunState, string> = {
  planned: 'Planned',
  waits: 'Waits for the recording',
  onair: 'On air now',
  aired: 'Aired',
  missed: 'Missed',
  removed: 'Removed',
};

export const kindText = (kind: RerunKind) => (kind === 'day' ? 'Day' : 'Night');

/** "Rerun 1 · Planned · Day rerun time · planned by the app": Reruns and the edit form. */
export const rerunInfo = (r: Rerun) =>
  [
    `Rerun ${r.number}`,
    STATE_LABEL[r.state],
    `${kindText(r.kind)} rerun time`,
    r.set_by_host ? 'set by a host' : 'planned by the app',
  ].join(' · ');

/** An episode's reruns as row briefs: removed ones leave the line. */
export const briefsOf = (reruns: Rerun[]): RerunBrief[] =>
  reruns.flatMap(({ date, start_time, state, reason }) =>
    state === 'removed' ? [] : [{ date, start_time, state, reason }]
  );

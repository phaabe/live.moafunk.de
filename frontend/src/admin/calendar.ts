// Links for Add to calendar and Your calendar (flow rev 112–115). Google and
// Outlook take the event in the address; Apple and every other app get the
// .ics file from the server. The feed is the same file format, subscribed.
import { calendarApi, type ShowDetail } from './api';
import { episodeTimes } from './components/episode/phase';

const FEED_NAME = 'Moafunk · your episodes';

export interface CalendarLinks {
  google: string;
  outlook: string;
  ics: string;
}

/** 20261025T110000Z */
const stamp = (ms: number) => new Date(ms).toISOString().replace(/[-:]|\.\d{3}/g, '');

/** The episode's three add links, or null while it has no time. Same text as the server's .ics. */
export function episodeLinks(
  show: ShowDetail,
  /** The admin app's address: its hash routes follow it. */
  app = `${window.location.origin}${window.location.pathname}`
): CalendarLinks | null {
  const { startMs, endMs } = episodeTimes(show);
  if (startMs === null || endMs === null) return null;
  const title = `${show.title} · Moafunk`;
  const hosts = (show.hosts ?? []).map((h) => h.username).join(', ') || show.host_username;
  const details = [
    show.stream_mode === 'prerecorded' ? 'Pre-recorded' : 'Live',
    hosts ? `Hosts: ${hosts}` : '',
    `${app}#/shows/${show.id}`,
  ]
    .filter(Boolean)
    .join('\n');
  const google = new URLSearchParams({
    action: 'TEMPLATE',
    text: title,
    dates: `${stamp(startMs)}/${stamp(endMs)}`,
    details,
  });
  const outlook = new URLSearchParams({
    path: '/calendar/action/compose',
    rru: 'addevent',
    subject: title,
    startdt: new Date(startMs).toISOString(),
    enddt: new Date(endMs).toISOString(),
    body: details,
  });
  return {
    google: `https://calendar.google.com/calendar/render?${google}`,
    outlook: `https://outlook.live.com/calendar/0/deeplink/compose?${outlook}`,
    ics: calendarApi.fileUrl(show.id),
  };
}

export interface SubscribeLinks {
  google: string;
  apple: string;
  outlook: string;
}

/** Subscribe links for the feed. Google wants webcal:// in cid; Outlook takes the https link. */
export function subscribeLinks(feedUrl: string): SubscribeLinks {
  const webcal = feedUrl.replace(/^https?:/, 'webcal:');
  return {
    google: `https://calendar.google.com/calendar/render?${new URLSearchParams({ cid: webcal })}`,
    apple: webcal,
    outlook: `https://outlook.live.com/calendar/0/addfromweb?${new URLSearchParams({ url: feedUrl, name: FEED_NAME })}`,
  };
}

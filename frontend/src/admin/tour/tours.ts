import { TAB } from '../components/episode/phase';

/**
 * The page help tours: the "?" in the nav bar walks through the important
 * parts of a host page, one step after another. Targets are `data-tour`
 * marks on the page; a step whose target is not on the page is skipped.
 */
export type Side = 'top' | 'right' | 'bottom' | 'left';

export interface TourStep {
  /** No target: a box in the middle of the dark page. */
  target?: string;
  title: string;
  text: string;
  /** Where the bubble goes; it flips when there is no room. */
  side: Side;
  /** The welcome box of a host's first visit: "Not now" or "Show me around". */
  welcome?: boolean;
}

export interface Tour {
  /** "Dashboard · step 2 of 6" */
  page: string;
  steps: TourStep[];
}

const at = (mark: string) => `[data-tour="${mark}"]`;

/** Every tour starts with what the page is for, with no part lit. */
const intro = (text: string): TourStep => ({
  title: 'What this page is for',
  text,
  side: 'bottom',
});

/** The box a host sees on their first visit to the Dashboard. */
export const welcomeStep = (name: string): TourStep => ({
  title: `Hi ${name}!`,
  text: 'Welcome to Moafunk. Here you book your show dates, do the soundcheck, go live and share your episodes. Want a short look around?',
  side: 'bottom',
  welcome: true,
});

/** Every tour ends on the "?" itself. */
const HELP: TourStep = {
  target: at('help'),
  title: 'Help any time',
  text: 'That was this page. Press ? on any page to see its tour again.',
  side: 'bottom',
};

const tab = (i: number) => at(`episode-tab-${i}`);

/** By route name. */
export const TOURS: Record<string, Tour> = {
  dashboard: {
    page: 'Dashboard',
    steps: [
      intro(
        'Your start page: who is on air now, your next show, the episodes of all shows, notes from the other hosts and every Moafunk show.'
      ),
      {
        target: at('on-air'),
        title: 'On air',
        text: 'Who is live right now and how many people listen. When nobody streams, it shows the next show.',
        side: 'bottom',
      },
      {
        target: at('next-show'),
        title: 'My next show',
        text: 'Your next booked episode. Open it for the soundcheck, the Instagram posts and Go Live.',
        side: 'bottom',
      },
      {
        target: at('episodes'),
        title: 'Episodes',
        text: 'Past and upcoming episodes of all shows. Switch with Past / Upcoming, page with the arrows.',
        side: 'top',
      },
      {
        target: at('chalkboard'),
        title: 'Chalkboard',
        text: 'Short notes for all hosts. A note stays for 7 days, then it goes away.',
        side: 'left',
      },
      {
        target: at('shows'),
        title: 'Shows',
        text: 'All Moafunk shows, most episodes first. Yours is marked.',
        side: 'top',
      },
      HELP,
    ],
  },
  'show-detail': {
    page: 'Episode',
    steps: [
      intro(
        'Everything for one episode: do the soundcheck, go live, then check the recording and the Instagram posts.'
      ),
      {
        target: at('episode'),
        title: 'This episode',
        text: 'Name, date and time of the episode. Edit the details or cancel the booking here.',
        side: 'bottom',
      },
      {
        target: tab(TAB.soundcheck),
        title: 'Soundcheck',
        text: 'Do this first: music, mic, server and return feed. The yellow step is the one to do now.',
        side: 'bottom',
      },
      {
        target: tab(TAB.onAir),
        title: 'On air',
        text: 'Counts down to your start. At start time it turns into Go Live. The step opens in the card below.',
        side: 'bottom',
      },
      {
        target: tab(TAB.recording),
        title: 'Recording',
        text: 'After the show: listen to the recording, cut it and upload it to SoundCloud.',
        side: 'bottom',
      },
      {
        target: tab(TAB.instagram),
        title: 'Instagram',
        text: 'A post before the show, a story while you are on air, a post after. Click the box to set them up.',
        side: 'bottom',
      },
      HELP,
    ],
  },
  shows: {
    page: 'My Show',
    steps: [
      intro(
        'Your shows. Open a show to see all its episodes, book the next date, or start a new show.'
      ),
      {
        target: at('show-card'),
        title: 'Your show',
        text: 'Click the card to open the Show page with all its episodes.',
        side: 'right',
      },
      {
        target: at('show-soon'),
        title: 'Next date',
        text: 'When your next episode is: Today, Tomorrow or in n days.',
        side: 'right',
      },
      {
        target: at('show-facts'),
        title: 'Facts',
        text: 'Next episode, rhythm and hosts of the show at a glance.',
        side: 'right',
      },
      {
        target: at('book-slot'),
        title: 'Book Slot',
        text: 'Pick a date for the next episode. Free dates follow the rhythm of the show.',
        side: 'right',
      },
      {
        target: at('new-show'),
        title: 'New show',
        text: 'Start another show with its own cover, rhythm and hosts.',
        side: 'bottom',
      },
      HELP,
    ],
  },
};

/** Only hosts: other roles get other pages on these routes. */
export function tourFor(routeName: unknown, role: string | undefined): Tour | null {
  if (role !== 'host' || typeof routeName !== 'string') return null;
  return TOURS[routeName] ?? null;
}

export interface Box {
  top: number;
  left: number;
  width: number;
  height: number;
}

export interface Placement {
  top: number;
  left: number;
  side: Side;
  /** Where the notch sits along the bubble's edge, in px. */
  notch: number;
}

const GAP = 18;
const MARGIN = 12;
const OPPOSITE: Record<Side, Side> = { top: 'bottom', bottom: 'top', left: 'right', right: 'left' };
const clamp = (v: number, lo: number, hi: number) => Math.max(lo, Math.min(v, Math.max(lo, hi)));

/** Room for the bubble on each side of the target. */
function room(t: Box, view: { width: number; height: number }): Record<Side, number> {
  return {
    top: t.top,
    bottom: view.height - t.top - t.height,
    left: t.left,
    right: view.width - t.left - t.width,
  };
}

/**
 * The bubble next to the target, on its own side if it fits, else the
 * opposite one, else the side with the most room. It stays in the viewport.
 */
export function place(
  t: Box,
  pop: { width: number; height: number },
  view: { width: number; height: number },
  side: Side
): Placement {
  const free = room(t, view);
  const need = (s: Side) => (s === 'top' || s === 'bottom' ? pop.height : pop.width) + GAP + MARGIN;
  const order: Side[] = [side, OPPOSITE[side]];
  let pick = order.find((s) => free[s] >= need(s));
  if (!pick) {
    pick = (Object.keys(free) as Side[]).reduce((a, b) =>
      free[b] - need(b) > free[a] - need(a) ? b : a
    );
  }
  const cx = t.left + t.width / 2;
  const cy = t.top + t.height / 2;
  if (pick === 'top' || pick === 'bottom') {
    const left = clamp(cx - pop.width / 2, MARGIN, view.width - pop.width - MARGIN);
    const raw = pick === 'bottom' ? t.top + t.height + GAP : t.top - GAP - pop.height;
    return {
      side: pick,
      left,
      top: clamp(raw, MARGIN, view.height - pop.height - MARGIN),
      notch: clamp(cx - left, 24, pop.width - 24),
    };
  }
  const top = clamp(cy - pop.height / 2, MARGIN, view.height - pop.height - MARGIN);
  const raw = pick === 'right' ? t.left + t.width + GAP : t.left - GAP - pop.width;
  return {
    side: pick,
    top,
    left: clamp(raw, MARGIN, view.width - pop.width - MARGIN),
    notch: clamp(cy - top, 24, pop.height - 24),
  };
}

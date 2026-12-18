import { defineStore } from 'pinia';
import { computed, ref } from 'vue';
import { settingsApi, type TourTexts, type WelcomeText } from '../api';
import { HELP_TARGET, welcomeStep, type Tour, type TourStep } from '../tour/tours';

/** Seen lists from before the server kept them: per browser. */
const SEEN_KEY = 'tour_seen';
const WELCOME_KEY = 'welcome_seen';
/** The welcome box in the seen list; `start-message:<version>` once an admin raised the version. */
const START_MESSAGE = 'start-message';

function readList(key: string): string[] {
  try {
    const list: unknown = JSON.parse(localStorage.getItem(key) ?? '[]');
    return Array.isArray(list) ? list.filter((x): x is string => typeof x === 'string') : [];
  } catch {
    return [];
  }
}

function saveList(key: string, list: string[]) {
  try {
    localStorage.setItem(key, JSON.stringify(list));
  } catch {
    // No storage (private mode): it shows again next visit.
  }
}

/**
 * Takes this user's entries out of the old per-browser lists, as server keys:
 * `<id>:<key>` and bare keys (from before ids, and the e2e seed) are tours,
 * `<id>` and `<id>:<version>` the welcome box. Other users' entries stay for
 * their own next login. They leave the browser once the server has them.
 */
function localSeen(userId: number): { keys: string[]; drop: () => void } {
  const mine = `${userId}:`;
  const tours = readList(SEEN_KEY);
  const welcomes = readList(WELCOME_KEY);
  const tourMine = (k: string) => k.startsWith(mine) || !/^\d+:/.test(k);
  const welcomeMine = (k: string) => k === String(userId) || k.startsWith(mine);
  const keys = [
    ...tours.filter(tourMine).map((k) => (k.startsWith(mine) ? k.slice(mine.length) : k)),
    ...welcomes
      .filter(welcomeMine)
      .map((k) =>
        k.startsWith(mine) ? `${START_MESSAGE}:${k.slice(mine.length)}` : START_MESSAGE
      ),
  ];
  const drop = () => {
    saveList(
      SEEN_KEY,
      tours.filter((k) => !tourMine(k))
    );
    saveList(
      WELCOME_KEY,
      welcomes.filter((k) => !welcomeMine(k))
    );
  };
  return { keys, drop };
}

/** On the page and laid out: a hidden tab or a missing card has no box. */
function shown(target: string): boolean {
  const el = document.querySelector(target);
  return !!el && el.getClientRects().length > 0;
}

/** The running page help tour; it opens on a first visit, and the "?" in the nav bar starts and ends it. */
export const useTourStore = defineStore('tour', () => {
  const page = ref('');
  const steps = ref<TourStep[]>([]);
  const index = ref(0);
  /** Set by a page with more than one tour, e.g. "listen" on another host's finished episode. */
  const variant = ref<string | null>(null);
  /** Tour keys this user opened once, and the welcome box (START_MESSAGE); kept on the server. */
  const seen = ref<string[]>([]);
  /** The seen list came from the server: without it nothing opens by itself. */
  let seenLoaded = false;
  /** Admin edits of the tour texts (Configuration › Help tours). */
  const texts = ref<TourTexts>({});
  /** Admin edit of the start message (same page). */
  const welcomeText = ref<WelcomeText>({});
  /** The edits and the seen list were asked for (failed edits: the defaults show). */
  const textsReady = ref(false);
  /** The tour that "Show me around" in the welcome box starts. */
  let afterWelcome: { routeName: string; tour: Tour } | null = null;
  /** Raised by stop(), so a tour still waiting for its part (startWhenShown) does not start. */
  let stops = 0;
  /** The whole running tour, with the parts that are not on the page. */
  let running: Tour | null = null;

  const step = computed(() => steps.value[index.value] ?? null);
  const last = computed(() => index.value === steps.value.length - 1);

  /** The tour of a page: its route name, plus the variant the page set. */
  const keyFor = (routeName: unknown) =>
    variant.value ? `${String(routeName)}:${variant.value}` : String(routeName);

  const isSeen = (key: string) => seen.value.includes(key);

  function markSeen(key: string) {
    seen.value = [...seen.value, key];
    // Not saved: it opens once more on the next visit.
    settingsApi.markToursSeen([key]).catch(() => {});
  }

  const onPage = (tour: Tour) => tour.steps.filter((s) => !s.target || shown(s.target));

  function start(routeName: string, tour: Tour) {
    const here = onPage(tour);
    if (here.length === 0) return;
    running = tour;
    page.value = tour.page;
    steps.value = here;
    index.value = 0;
    if (!isSeen(routeName)) markSeen(routeName);
  }

  /** On the first step, take in parts that a fetch put on the page after the start. */
  function refresh() {
    if (!running || index.value > 0) return;
    const here = onPage(running);
    if (here.length > steps.value.length) steps.value = here;
  }

  /**
   * Starts once a part of the tour is laid out: a card that was just opened may
   * mount after a fetch (the Studio). After 2 s it starts with what is there.
   */
  async function startWhenShown(routeName: string, tour: Tour) {
    const parts = tour.steps.flatMap((s) => (s.target ? [s.target] : []));
    const before = stops;
    for (let i = 0; i < 120 && stops === before && !parts.some(shown); i++) {
      await new Promise((done) => requestAnimationFrame(done));
    }
    if (stops === before) start(routeName, tour);
  }

  /**
   * Opens the page's tour by itself when this user never had it: once the page
   * shows a part of it and no dialog is open. A page that fails to load has no tour.
   */
  async function startOnFirstVisit(routeName: string, tour: Tour) {
    if (!seenLoaded || step.value || isSeen(routeName)) return;
    const parts = tour.steps.flatMap((s) =>
      s.target && s.target !== HELP_TARGET ? [s.target] : []
    );
    const before = stops;
    const ready = () => parts.some(shown) && !shown('[aria-modal="true"]');
    while (stops === before && !ready()) {
      await new Promise((done) => setTimeout(done, 100));
    }
    if (stops === before && !step.value) start(routeName, tour);
  }

  /**
   * A host's first visit: a welcome box, then the page tour if they want it.
   * When an admin raises the start message's version, it shows once more.
   */
  function welcome(name: string, routeName: string, tour: Tour) {
    const version = welcomeText.value.version ?? 0;
    // Version 0 keeps the bare key, so users who saw the box before this stay done.
    const key = version ? `${START_MESSAGE}:${version}` : START_MESSAGE;
    if (!seenLoaded || isSeen(key) || step.value) return;
    markSeen(key);
    afterWelcome = { routeName, tour };
    page.value = tour.page;
    steps.value = [welcomeStep(name, welcomeText.value)];
    index.value = 0;
  }

  /** For each signed-in user. A failed load keeps the default texts; a failed seen list opens nothing by itself. */
  async function loadTexts(userId: number) {
    textsReady.value = false;
    seenLoaded = false;
    seen.value = [];
    const [tours, start, server] = await Promise.allSettled([
      settingsApi.getTours(),
      settingsApi.getWelcome(),
      settingsApi.getToursSeen(),
    ]);
    if (tours.status === 'fulfilled') texts.value = tours.value;
    if (start.status === 'fulfilled') welcomeText.value = start.value;
    if (server.status === 'fulfilled') {
      const local = localSeen(userId);
      const moving = local.keys.filter((k) => !server.value.includes(k));
      seen.value = [...server.value, ...moving];
      seenLoaded = true;
      if (moving.length) {
        // Not moved: the browser keeps them and tries again on the next load.
        settingsApi.markToursSeen(moving).then(local.drop, () => {});
      } else local.drop();
    }
    textsReady.value = true;
  }

  function stop() {
    stops++;
    running = null;
    steps.value = [];
    index.value = 0;
    afterWelcome = null;
  }

  function next() {
    if (step.value?.welcome) {
      const then = afterWelcome;
      stop();
      if (then) start(then.routeName, then.tour);
    } else if (last.value) stop();
    else index.value++;
  }

  function back() {
    if (index.value > 0) index.value--;
  }

  return {
    page,
    steps,
    index,
    step,
    last,
    variant,
    keyFor,
    seen,
    isSeen,
    texts,
    welcomeText,
    textsReady,
    loadTexts,
    start,
    startWhenShown,
    startOnFirstVisit,
    refresh,
    welcome,
    stop,
    next,
    back,
  };
});

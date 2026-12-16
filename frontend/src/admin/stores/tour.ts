import { defineStore } from 'pinia';
import { computed, ref } from 'vue';
import { settingsApi, type TourTexts, type WelcomeText } from '../api';
import { welcomeStep, type Tour, type TourStep } from '../tour/tours';

const SEEN_KEY = 'tour_seen';
const WELCOME_KEY = 'welcome_seen';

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

/** On the page and laid out: a hidden tab or a missing card has no box. */
function shown(target: string): boolean {
  const el = document.querySelector(target);
  return !!el && el.getClientRects().length > 0;
}

/** The running page help tour; the "?" in the nav bar starts and ends it. */
export const useTourStore = defineStore('tour', () => {
  const page = ref('');
  const steps = ref<TourStep[]>([]);
  const index = ref(0);
  /** Set by a page with more than one tour, e.g. "listen" on another host's finished episode. */
  const variant = ref<string | null>(null);
  /** Tour keys (route names) whose tour was opened once; the "?" loses its dot. */
  const seen = ref<string[]>(readList(SEEN_KEY));
  /** User ids that got the welcome box; `<id>:<version>` once an admin raised the version. */
  const welcomed = ref<string[]>(readList(WELCOME_KEY));
  /** Admin edits of the tour texts (Configuration › Help tours). */
  const texts = ref<TourTexts>({});
  /** Admin edit of the start message (same page). */
  const welcomeText = ref<WelcomeText>({});
  /** The edits were asked for once (or failed: then the defaults show). */
  const textsReady = ref(false);
  /** The tour that "Show me around" in the welcome box starts. */
  let afterWelcome: { routeName: string; tour: Tour } | null = null;
  /** Raised by stop(), so a tour still waiting for its part (startWhenShown) does not start. */
  let stops = 0;

  const step = computed(() => steps.value[index.value] ?? null);
  const last = computed(() => index.value === steps.value.length - 1);

  function start(routeName: string, tour: Tour) {
    const here = tour.steps.filter((s) => !s.target || shown(s.target));
    if (here.length === 0) return;
    page.value = tour.page;
    steps.value = here;
    index.value = 0;
    if (!seen.value.includes(routeName)) {
      seen.value = [...seen.value, routeName];
      saveList(SEEN_KEY, seen.value);
    }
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
   * A host's first visit: a welcome box, then the page tour if they want it.
   * When an admin raises the start message's version, it shows once more.
   * shortcut: "first" is per browser (localStorage); a flag on the user would make it per account.
   */
  function welcome(userId: number, name: string, routeName: string, tour: Tour) {
    const version = welcomeText.value.version ?? 0;
    // Version 0 keeps the bare id, so users who saw the box before this stay done.
    const id = version ? `${userId}:${version}` : String(userId);
    if (welcomed.value.includes(id) || step.value) return;
    welcomed.value = [...welcomed.value, id];
    saveList(WELCOME_KEY, welcomed.value);
    afterWelcome = { routeName, tour };
    page.value = tour.page;
    steps.value = [welcomeStep(name, welcomeText.value)];
    index.value = 0;
  }

  /** A failed load keeps the default texts. */
  async function loadTexts() {
    const [tours, start] = await Promise.allSettled([
      settingsApi.getTours(),
      settingsApi.getWelcome(),
    ]);
    if (tours.status === 'fulfilled') texts.value = tours.value;
    if (start.status === 'fulfilled') welcomeText.value = start.value;
    textsReady.value = true;
  }

  function stop() {
    stops++;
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
    seen,
    texts,
    welcomeText,
    textsReady,
    loadTexts,
    start,
    startWhenShown,
    welcome,
    stop,
    next,
    back,
  };
});

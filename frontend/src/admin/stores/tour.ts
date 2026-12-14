import { defineStore } from 'pinia';
import { computed, ref } from 'vue';
import type { Tour, TourStep } from '../tour/tours';

const SEEN_KEY = 'tour_seen';

function readSeen(): string[] {
  try {
    const list: unknown = JSON.parse(localStorage.getItem(SEEN_KEY) ?? '[]');
    return Array.isArray(list) ? list.filter((x): x is string => typeof x === 'string') : [];
  } catch {
    return [];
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
  /** Route names whose tour was opened once; the "?" loses its dot. */
  const seen = ref<string[]>(readSeen());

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
      try {
        localStorage.setItem(SEEN_KEY, JSON.stringify(seen.value));
      } catch {
        // No storage (private mode): the dot comes back next visit.
      }
    }
  }

  function stop() {
    steps.value = [];
    index.value = 0;
  }

  function next() {
    if (last.value) stop();
    else index.value++;
  }

  function back() {
    if (index.value > 0) index.value--;
  }

  return { page, steps, index, step, last, seen, start, stop, next, back };
});

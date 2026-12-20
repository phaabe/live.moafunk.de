<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue';
import { BaseButton } from '@shared/components';
import {
  calendarApi,
  playlistsApi,
  rerunsApi,
  seriesApi,
  showsApi,
  type BookedTime,
  type PlaylistSlot,
  type ShowDetail,
  type WeekRerun,
} from '../api';
import { lengthBetween } from '../bookSlot';
import { episodeDay } from '../episodeRow';
import { useAuthStore } from '../stores/auth';
import { useTourStore } from '../stores/tour';
import { usePlaylists } from '../composables/usePlaylists';
import BoardIcon from '../components/BoardIcon.vue';
import CalendarAskDialog from '../components/calendar/CalendarAskDialog.vue';
import type { SlotSave } from '../components/playlists/SlotDialog.vue';
import WeekGrid from '../components/playlists/WeekGrid.vue';
import PlanHourCard from '../components/timetable/PlanHour.vue';
import {
  dragged,
  markParts,
  snapHour,
  spanned,
  weekMinute,
  type Draft,
  type Edge,
  type PlanHour,
  type PlanKind,
} from '../components/timetable/plan';
import {
  blockStart,
  listText,
  pickOf,
  slotLabel,
  variantsOf,
} from '../components/playlists/variants';
import {
  addDays,
  blockKey,
  blockTime,
  clock,
  minutes,
  mondayOf,
  slotDays,
  slotRepeats,
  weekBlocks,
  DAYS,
  type Block,
} from '../components/playlists/weekPlan';

// Flow screen `schedule` (rev 126): everything on air in seven days with 24
// hours. Premieres light, reruns dashed, playlists violet, the standard
// playlist's empty hours dashed (empty when off air, the default). The host's
// own premieres and reruns have a yellow outline. Filter (rev 128) opens four
// switches that say what the week shows. A click on a block shows it in the
// card on the right; a click on a free spot marks its full hour and the card
// shows Plan this hour (rev 131), a drag over free hours marks them. Edit on
// a premiere, a rerun or a playlist time changes it in the same card (rev
// 134). The new item and the edited one can be dragged in the week, in steps
// of 1 h, and the card follows. Open playlist goes to its page. Past hours and
// blocks are less bright and read-only. On phones one day as a list. On a
// computer the week fits the window.

const auth = useAuthStore();
/** Without playlists on the server: no Playlist times switch, no playlist in the week. */
const withPlaylists = !!auth.user?.playlists;
const { info, error, change, berlin, canChange } = usePlaylists({ enabled: withPlaylists });

// ---------- what the week shows ----------
const FILTERS_KEY = 'schedule_filters';
interface Filters {
  premieres: boolean;
  reruns: boolean;
  playlists: boolean;
  mine: boolean;
}
function savedFilters(): Filters {
  const all = { premieres: true, reruns: true, playlists: true, mine: false };
  try {
    return { ...all, ...JSON.parse(localStorage.getItem(FILTERS_KEY) ?? '{}') };
  } catch {
    return all;
  }
}
const filters = ref(savedFilters());
watch(filters, (f) => localStorage.setItem(FILTERS_KEY, JSON.stringify(f)), { deep: true });
const playlistsShown = computed(() => withPlaylists && filters.value.playlists);

// Filter opens the switches; a second click, Escape or a click outside closes them.
const filtering = ref(false);
const filterBox = ref<HTMLElement | null>(null);
function closeFilter(e: Event) {
  const out =
    e instanceof KeyboardEvent ? e.key === 'Escape' : !filterBox.value?.contains(e.target as Node);
  if (out) filtering.value = false;
}
function listenFilter(on: boolean) {
  for (const type of ['click', 'keydown']) {
    if (on) document.addEventListener(type, closeFilter);
    else document.removeEventListener(type, closeFilter);
  }
}
watch(filtering, listenFilter);

const thisWeek = computed(() => mondayOf(berlin.value.date));
const weeks = ref(0);
const monday = computed(() => addDays(thisWeek.value, weeks.value * 7));
const today = computed(() => (weeks.value ? -1 : Math.floor(berlin.value.minute / 1440)));

// The premieres and reruns of the week; without them the playlists still show.
const shows = ref<BookedTime[]>([]);
const reruns = ref<WeekRerun[]>([]);
const showsError = ref(false);
const rerunsError = ref(false);
async function loadReruns(from: string) {
  try {
    const week = await rerunsApi.week(addDays(from, -1), addDays(from, 6));
    if (from !== monday.value) return;
    reruns.value = week.reruns;
    rerunsError.value = false;
  } catch (e) {
    console.error('Failed to load the reruns:', e);
    rerunsError.value = true;
  }
}
async function loadShows(from: string) {
  try {
    // One day more in front: a show can end after midnight.
    const { times } = await seriesApi.bookedTimes(addDays(from, -1), addDays(from, 6));
    if (from !== monday.value) return;
    shows.value = times;
    showsError.value = false;
  } catch (e) {
    console.error('Failed to load the booked shows:', e);
    showsError.value = true;
  }
}
watch(
  monday,
  (from) => {
    shows.value = [];
    reruns.value = [];
    void loadReruns(from);
    void loadShows(from);
  },
  { immediate: true }
);

/** Everything that plays, whatever the switches say: a free hour is free only here. */
const fullDays = computed(() =>
  weekBlocks(
    monday.value,
    withPlaylists ? (info.value?.slots ?? []) : [],
    shows.value,
    reruns.value
  )
);
const days = computed(() => {
  const f = filters.value;
  const ours = <T extends { mine?: boolean }>(list: T[]) =>
    f.mine ? list.filter((x) => x.mine) : list;
  const blocks = weekBlocks(
    monday.value,
    playlistsShown.value ? (info.value?.slots ?? []) : [],
    f.premieres ? ours(shows.value) : [],
    f.reruns ? ours(reruns.value) : []
  );
  return blocks.map((items, i) => {
    const date = addDays(monday.value, i);
    return {
      name: DAYS[i],
      date: episodeDay(date).slice(3),
      items,
    };
  });
});
const standard = computed(() => info.value?.playlists.find((p) => p.standard));
const playlistOf = (b: Block) =>
  b.slot ? info.value?.playlists.find((p) => p.id === b.slot!.playlist_id) : standard.value;
/** A playlist time: the playlist, with the variants that play; random names its pick. */
function planName(b: Block, slot: PlaylistSlot) {
  const p = playlistOf(b);
  if (slot.target !== 'random') return slotLabel(slot, p);
  const pick = pickOf(slot, p, blockStart(b, monday.value));
  return pick ? `${p?.name ?? ''} · ${pick.name}` : (p?.name ?? '');
}
const nameOf = (b: Block) =>
  b.show
    ? (b.show.name ?? 'Show')
    : b.rerun
      ? b.rerun.name
      : b.slot
        ? planName(b, b.slot)
        : (standard.value?.name ?? '');
const KIND = computed(() => ({
  plan: 'Playlist',
  standard: standard.value ? 'Standard' : 'Off air',
  show: 'Premiere',
  rerun: 'Rerun',
}));
const labelOf = (b: Block) =>
  `${KIND.value[b.kind]}: ${nameOf(b) || 'nothing plays'}, ${DAYS[b.day]} ${blockTime(b)}`;
const mine = (b: Block) => !!(b.show?.mine || b.rerun?.mine);
/** An empty hour while the station is off air (no standard playlist), or with playlists hidden. */
const isOff = (b: Block) => b.kind === 'standard' && (!standard.value || !playlistsShown.value);
/** Minutes from this Monday 00:00 to now; another week is all past or all ahead. */
const nowInWeek = computed(() => berlin.value.minute - weeks.value * 7 * 1440);
const isPast = (b: Block) => b.day * 1440 + b.to <= nowInWeek.value;

// ---------- size: on a computer the week fits the window ----------
const MAX_HOUR = 28;
const MIN_HOUR = 14;
const page = ref<HTMLElement | null>(null);
const weekCard = ref<HTMLElement | null>(null);
const hour = ref(MAX_HOUR);
/** A block's height in pixels. */
const px = (b: Block) => ((b.to - b.from) / 60) * hour.value;
function fit() {
  const card = weekCard.value;
  if (!card || window.innerWidth <= 760) return; // phones: the day list scrolls
  const main = card.closest('main');
  const below = (main && parseFloat(getComputedStyle(main).paddingBottom)) || 0;
  const top = card.getBoundingClientRect().top + window.scrollY;
  const rest = card.offsetHeight - 24 * hour.value; // the card without its 24 hours
  const room = Math.floor((window.innerHeight - top - rest - below) / 24);
  hour.value = Math.min(MAX_HOUR, Math.max(MIN_HOUR, room));
}
let resized: ResizeObserver | undefined;
onMounted(() => {
  window.addEventListener('resize', fit);
  // The page grows when the week loads or an error line shows.
  if (typeof ResizeObserver !== 'undefined' && page.value) {
    resized = new ResizeObserver(fit);
    resized.observe(page.value);
  }
});
onBeforeUnmount(() => {
  window.removeEventListener('resize', fit);
  resized?.disconnect();
  listenFilter(false);
  listenDrag(false);
});

// ---------- selection ----------
const pickedKey = ref<string | null>(null);
/**
 * The new item on a free hour; the card shows Plan this hour. Its draft can
 * be dragged like an edited item's. `sized`: its length was set in the week,
 * so Premiere and Playlist start with it.
 */
const creating = ref<{ id: number; draft: Draft; sized: boolean } | null>(null);
let plans = 0;
/** The item Edit changes: where it was and where it will be. */
const editing = ref<{ block: Block; was: Draft; draft: Draft } | null>(null);
/** The form open in Plan this hour: the mark takes its look. */
const markKind = ref<PlanKind | null>(null);
const day = ref(0);
const all = computed(() => [...days.value.flatMap((d) => d.items), ...fullDays.value.flat()]);
const picked = computed(() => all.value.find((b) => blockKey(b) === pickedKey.value) ?? null);
const blockNow = () => {
  const minute = berlin.value.minute % 1440;
  return days.value[today.value]?.items.find((b) => b.from <= minute && minute < b.to);
};
/** This week starts with what plays now, unless that is a free hour; another week with nothing. */
function selectStart() {
  const now = blockNow();
  day.value = Math.max(today.value, 0);
  pickedKey.value = now && now.kind !== 'standard' ? blockKey(now) : null;
  closeCard();
}
watch([() => !!info.value, weeks], selectStart, { immediate: true });

function openDay(i: number) {
  day.value = i;
  pickedKey.value = null;
  closeCard();
}

// ---------- Plan this hour ----------
/**
 * A click on a block: a free one marks the full hour under the click (the
 * first one on a phone or by keyboard). An hour that a hidden block has
 * (switched off in Filter) shows that block.
 */
function pickBlock(b: Block, e?: MouseEvent) {
  if (ranged) return; // the click that ends a drag over free hours
  closeCard();
  if (b.kind !== 'standard') {
    pickedKey.value = blockKey(b);
    return;
  }
  const el = e?.currentTarget as HTMLElement | undefined;
  plan(b, e && el ? e.clientY - el.getBoundingClientRect().top : 0);
}
/** Marks the free hour `y` px down in block `b` as a new item; its draft, or null. */
function plan(b: Block, y: number, sized = false): Draft | null {
  const from = snapHour(b.from, b.to, b.from + (y / hour.value) * 60);
  const there = fullDays.value[b.day].find((x) => x.from <= from && from < x.to);
  if (!there || there.kind !== 'standard') {
    pickedKey.value = there ? blockKey(there) : null;
    return null;
  }
  pickedKey.value = null;
  editBad.value = false;
  markKind.value = null;
  const draft = { start: b.day * 1440 + from, length: Math.min(60, there.to - from) };
  creating.value = { id: ++plans, draft, sized };
  return draft;
}
/** The new item's hour: its start, free until the next block that plays (none when taken). */
const planned = computed<PlanHour | null>(() => {
  const d = creating.value?.draft;
  if (!d) return null;
  const day = Math.floor(d.start / 1440);
  const from = d.start % 1440;
  const there = fullDays.value[day]?.find((x) => x.from <= from && from < x.to);
  const until = there?.kind === 'standard' ? there.to : from;
  return { day, date: addDays(monday.value, day), from, until };
});
/** A new item may not start on a taken hour; empty and as a premiere it ends in its free time. */
const createBad = computed(() => {
  const p = planned.value;
  if (!p) return false;
  const end = p.from + creating.value!.draft.length;
  return p.until <= p.from || ((!markKind.value || markKind.value === 'premiere') && end > p.until);
});
/** The form's kind and length; a length set in the week stays (a rerun is as long as its episode). */
function onMark(kind: PlanKind | null, minutes: number) {
  markKind.value = kind;
  const c = creating.value;
  if (!c) return;
  if (kind === 'rerun') c.sized = false;
  if (!c.sized) c.draft = { ...c.draft, length: minutes };
}
const plannedPast = computed(
  () => !!planned.value && planned.value.day * 1440 + planned.value.from < nowInWeek.value
);
const nowPlays = computed(() =>
  standard.value
    ? `Standard playlist ${standard.value.name} plays here.`
    : 'Nothing is planned, so the station is off air.'
);
/**
 * A draft's parts in a day column; the first has the top edge, the last the
 * bottom one. The new item is yellow, then the look of the form's kind.
 */
const partsIn = (t: { draft: Draft } | null, d: number) => {
  if (!t) return [];
  const parts = markParts(t.draft.start, t.draft.start + t.draft.length);
  return parts
    .map((m, i) => ({ ...m, first: i === 0, last: i === parts.length - 1 }))
    .filter((m) => m.day === d);
};
const markStyle = (m: { from: number; to: number }) => ({
  top: `${(m.from / 60) * hour.value + 1}px`,
  height: `${((m.to - m.from) / 60) * hour.value - 2}px`,
});
// ---------- edit mode (flow rev 134) ----------
/** The form says the draft's time may not be taken. */
const editBad = ref(false);
/** The week shows a taken time red; a drop there jumps back. */
const bad = computed(() => editBad.value || createBad.value);
/** The draft a drag changes: the edited item, else the new one. */
const held = () => editing.value ?? creating.value;
const draft = computed<Draft | null>({
  get: () => held()?.draft ?? null,
  set: (d) => {
    const t = held();
    if (t && d) t.draft = d;
  },
});
const span = (start: string, end: string | null) =>
  end ? lengthBetween(minutes(start), minutes(end)) : 60;
function startEdit(b: Block) {
  let was: Draft;
  if (b.show) {
    const s = b.show;
    was = {
      start: weekMinute(monday.value, s.date, s.start_time),
      length: span(s.start_time, s.end_time),
    };
  } else if (b.rerun) {
    const r = b.rerun;
    was = {
      start: weekMinute(monday.value, r.date, r.start_time),
      length: span(r.start_time, r.end_time),
    };
  } else {
    const s = b.slot!;
    const from = minutes(s.start);
    // The part after midnight starts the day before; a premiere can cut the start.
    const day = b.from < from ? b.day - 1 : b.day;
    was = { start: day * 1440 + from, length: span(s.start, s.end) || 1440 };
  }
  creating.value = null;
  editBad.value = false;
  editing.value = { block: b, was, draft: { ...was } };
}
/** One block of the edited item, where it was: hidden while the draft shows. */
function isEdited(b: Block) {
  const e = editing.value;
  if (!e) return false;
  const same = e.block.show
    ? b.show?.id === e.block.show.id
    : e.block.rerun
      ? b.rerun?.id === e.block.rerun.id
      : b.slot?.id === e.block.slot?.id;
  const at = b.day * 1440 + b.from;
  return same && at >= e.was.start && at < e.was.start + e.was.length;
}
/** The card's hour in edit mode: the draft's start, free up to the next premiere or playlist. */
const editHour = computed<PlanHour | null>(() => {
  const d = editing.value?.draft;
  if (!d) return null;
  const day = Math.floor(d.start / 1440);
  const from = ((d.start % 1440) + 1440) % 1440;
  const next = (fullDays.value[day] ?? []).find(
    (x) => x.from > from && x.kind !== 'standard' && !isEdited(x)
  );
  return {
    day,
    date: addDays(monday.value, day),
    from,
    until: Math.max(next?.from ?? 1440, from + d.length),
  };
});
const GHOST = { show: 'premiere', rerun: 'rerun', plan: 'playlist', standard: '' } as const;
/** Who may change it: admins any time, its hosts while upcoming; playlists need the right. */
function canEdit(b: Block) {
  if (isPast(b)) return false;
  const start = b.day * 1440 + b.from;
  if (b.show) return auth.isAdmin || (!!b.show.mine && start > nowInWeek.value);
  if (b.rerun) {
    return (auth.isAdmin || b.rerun.mine) && b.rerun.state === 'planned' && start > nowInWeek.value;
  }
  return !!b.slot;
}
function closeCard() {
  creating.value = null;
  editing.value = null;
}
/** A moved premiere or rerun was saved: the card shows it at its new time. */
async function editSaved() {
  const e = editing.value!.block;
  editing.value = null;
  await Promise.all([loadShows(monday.value), loadReruns(monday.value)]);
  const moved = fullDays.value
    .flat()
    .find((x) => (e.show ? x.show?.id === e.show.id : x.rerun?.id === e.rerun?.id));
  pickedKey.value = moved ? blockKey(moved) : null;
}

// Drag in the week: the body moves the draft (the edited item, else the new
// one) by days and hours, an edge changes its start or end. A drag from a
// free hour marks the free hours it goes over. Window listeners, as the draft
// changes columns.
let drag: {
  x: number;
  y: number;
  edge: Edge;
  /** Where the draft was: a drop on a taken time goes back there. */
  from: Draft;
  width: number;
  moved: boolean;
  sized: boolean;
  /** A drag from a free hour: its block and where in it the press was. */
  free?: { b: Block; y: number };
} | null = null;
/** A drag over free hours just ended: the click after it marks no single hour. */
let ranged = false;
function listenDrag(on: boolean) {
  for (const type of ['pointermove', 'pointerup', 'pointercancel'] as const) {
    const fn = type === 'pointermove' ? moveDrag : endDrag;
    if (on) window.addEventListener(type, fn);
    else window.removeEventListener(type, fn);
  }
}
function grab(e: PointerEvent) {
  const t = held();
  if (!t || e.button !== 0) return;
  e.preventDefault();
  const col = (e.currentTarget as HTMLElement).parentElement;
  drag = {
    x: e.clientX,
    y: e.clientY,
    edge: ((e.target as HTMLElement).dataset.edge ?? null) as Edge,
    from: t.draft,
    width: col?.getBoundingClientRect().width ?? 0,
    moved: false,
    sized: !!creating.value?.sized,
  };
  listenDrag(true);
}
/** A press on a free hour; by touch the week scrolls instead. */
function press(b: Block, e: PointerEvent) {
  if (b.kind !== 'standard' || e.button !== 0 || e.pointerType === 'touch') return;
  e.preventDefault();
  const top = (e.currentTarget as HTMLElement).getBoundingClientRect().top;
  drag = {
    x: e.clientX,
    y: e.clientY,
    edge: null,
    from: { start: 0, length: 0 },
    width: 0,
    moved: false,
    sized: false,
    free: { b, y: e.clientY - top },
  };
  listenDrag(true);
}
function moveDrag(e: PointerEvent) {
  if (!drag) return;
  const dx = e.clientX - drag.x;
  const dy = e.clientY - drag.y;
  if (!drag.moved && Math.hypot(dx, dy) < 4) return;
  const free = drag.free;
  if (free && !drag.moved) {
    // The hour under the press, as a click marks it; a hidden block there shows.
    editing.value = null;
    const d = plan(free.b, free.y, true);
    if (!d) {
      listenDrag(false);
      drag = null;
      return;
    }
    drag.from = d;
  }
  drag.moved = true;
  const t = held();
  if (!t) return;
  let next: Draft | null;
  if (free) {
    const r = spanned(drag.from.start % 1440, free.b.from + ((free.y + dy) / hour.value) * 60);
    next = { start: free.b.day * 1440 + r.from, length: r.to - r.from };
  } else {
    const days = drag.edge || !drag.width ? 0 : Math.round(dx / drag.width);
    next = dragged(drag.from, drag.edge, days, Math.round(dy / hour.value));
  }
  if (!next) return;
  t.draft = next;
  if (drag.edge && creating.value) creating.value.sized = true;
}
function endDrag() {
  listenDrag(false);
  const t = held();
  if (drag?.moved && t) {
    if (bad.value) {
      t.draft = drag.from;
      if (creating.value) creating.value.sized = drag.sized;
    }
    if (drag.free) {
      ranged = true;
      setTimeout(() => (ranged = false));
    }
  }
  drag = null;
}

/** A rerun was set: the card shows it. */
/** Book on Premiere: the week shows the new premiere, picked, and asks about the calendar. */
async function premiereBooked(id: number) {
  // A premiere cuts a rerun at its time.
  await Promise.all([loadShows(monday.value), loadReruns(monday.value), askCalendar(id)]);
  const set = fullDays.value.flat().find((b) => b.show?.id === id);
  pickedKey.value = set ? blockKey(set) : null;
  creating.value = null;
}
/** "Save this episode to your calendar?" (flow rev 113), unless the host said Don't ask again. */
const asking = ref<ShowDetail | null>(null);
const tourStore = useTourStore();
async function askCalendar(id: number) {
  try {
    if ((await calendarApi.get()).ask_after_booking) asking.value = await showsApi.get(id);
  } catch {
    // No question then: Add to calendar stays on the Episode page.
  }
}

async function rerunSet() {
  const p = planned.value!;
  await loadReruns(monday.value);
  const set = fullDays.value[p.day].find((b) => b.kind === 'rerun' && b.from === p.from);
  pickedKey.value = set ? blockKey(set) : null;
  creating.value = null;
}

const head = computed(
  () =>
    ({
      plan: 'Playlist',
      standard: standard.value ? 'Standard playlist' : 'Off air',
      show: 'Premiere',
      rerun: 'Rerun',
    })[picked.value?.kind ?? 'plan']
);
/** Random: the variants it picks from. */
const pool = computed(() => {
  const b = picked.value;
  if (b?.slot?.target !== 'random') return null;
  return listText(
    variantsOf(playlistOf(b), b.slot.variant_ids).map((v) => v.name),
    'or'
  );
});
const plays = computed(() => {
  const b = picked.value;
  if (!b) return '';
  return b.slot
    ? `${slotDays(b.slot)} · ${b.slot.start}–${b.slot.end}`
    : `${DAYS[b.day]} · ${blockTime(b)}`;
});
/** The name on the right: the episode for a premiere and a rerun. */
const pickedName = computed(() => {
  const b = picked.value;
  if (!b) return '';
  if (b.show) return b.show.title ?? nameOf(b);
  if (b.rerun) return b.rerun.title;
  return nameOf(b) || 'Nothing plays';
});
const firstAired = (r: WeekRerun) =>
  [episodeDay(r.first.date), r.first.start_time].filter(Boolean).join(' · ');
const episodeOf = (b: Block) => b.show?.id ?? b.rerun?.show_id;

// ---------- changes ----------
const busy = ref(false);

async function remove(id: number) {
  busy.value = true;
  await change(() => playlistsApi.removeSlot(id));
  busy.value = false;
}
/** Playlist in Plan this hour: a playlist time. */
const canAdd = computed(() => withPlaylists && canChange.value && !!info.value?.playlists.length);
/** Add or Save in the card: then the card shows the time. */
async function addSlot(slot: SlotSave) {
  const day = (editHour.value ?? planned.value)!.day;
  busy.value = true;
  if (await change(() => playlistsApi.saveSlot(slot))) {
    const from = minutes(slot.start);
    const added = fullDays.value[day]?.find((b) => b.kind === 'plan' && b.from === from);
    pickedKey.value = added ? blockKey(added) : null;
    closeCard();
  }
  busy.value = false;
}
</script>

<template>
  <div ref="page" class="host-page">
    <h1 class="sr-only">Timetable</h1>
    <p v-if="error" class="field-error" role="alert">{{ error }}</p>
    <div v-if="info || !withPlaylists" class="cols">
      <section ref="weekCard" class="board-card week" data-tour="pl-week">
        <div class="board-card-head week-head">
          <h2 class="board-card-title">
            {{ episodeDay(monday).slice(3) }}–{{ episodeDay(addDays(monday, 6)).slice(3) }}
          </h2>
          <div class="pager">
            <div ref="filterBox" class="filter" data-tour="schedule-shows">
              <button
                type="button"
                class="small"
                :aria-expanded="filtering"
                @click="filtering = !filtering"
              >
                Filter
              </button>
              <div v-if="filtering" class="filters" role="group" aria-label="What the week shows">
                <label><input v-model="filters.premieres" type="checkbox" />Premieres</label>
                <label><input v-model="filters.reruns" type="checkbox" />Reruns</label>
                <label v-if="withPlaylists"
                  ><input v-model="filters.playlists" type="checkbox" />Playlist times</label
                >
                <label><input v-model="filters.mine" type="checkbox" />Only mine</label>
              </div>
            </div>
            <button type="button" class="small" aria-label="Previous week" @click="weeks--">
              <BoardIcon name="back" :size="16" />
            </button>
            <button type="button" class="small" @click="weeks = 0">This week</button>
            <button type="button" class="small" aria-label="Next week" @click="weeks++">
              <BoardIcon name="chevron" :size="16" />
            </button>
          </div>
        </div>
        <p v-if="showsError" class="field-error shows-error">Could not load the booked shows.</p>
        <p v-if="rerunsError" class="field-error shows-error">Could not load the reruns.</p>

        <WeekGrid
          :days="days"
          :today="today"
          :now="berlin.minute % 1440"
          :day="day"
          :item-key="blockKey"
          :hour="hour"
          @day="openDay"
        >
          <template #default="{ item: b, style }">
            <button
              type="button"
              :class="[
                'block',
                b.kind,
                {
                  tight: px(b) < 56,
                  mine: mine(b),
                  off: isOff(b),
                  past: isPast(b),
                  moving: isEdited(b),
                },
              ]"
              :style="style"
              :aria-label="labelOf(b)"
              :aria-pressed="blockKey(b) === pickedKey"
              @pointerdown="press(b, $event)"
              @click="pickBlock(b, $event)"
            >
              <span>{{ nameOf(b) }}</span
              ><small v-if="px(b) >= 42 && !isOff(b)">{{ blockTime(b) }}</small>
            </button>
          </template>
          <template #line="{ item: b }">
            <button
              type="button"
              :class="['line', b.kind, { mine: mine(b), off: isOff(b), past: isPast(b) }]"
              :aria-label="labelOf(b)"
              :aria-pressed="blockKey(b) === pickedKey"
              @click="pickBlock(b)"
            >
              <span class="line-time">{{ blockTime(b) }}</span
              ><b>{{ nameOf(b) }}</b
              ><small>{{ KIND[b.kind] }}</small>
            </button>
          </template>
          <template #col="{ day: d }">
            <span
              v-for="m in partsIn(creating, d)"
              :key="m.from"
              :class="['hour-mark', 'drag', markKind, { past: plannedPast, bad }]"
              :style="markStyle(m)"
              aria-hidden="true"
              @pointerdown="grab"
              ><i v-if="m.first && markKind !== 'rerun'" class="edge top" data-edge="top"></i
              ><small v-if="m.first"
                >{{ clock(m.from) }}–{{
                  clock(creating!.draft.start + creating!.draft.length)
                }}</small
              ><i v-if="m.last && markKind !== 'rerun'" class="edge bottom" data-edge="bottom"></i
            ></span>
            <span
              v-for="g in partsIn(editing, d)"
              :key="`g${g.from}`"
              :class="['hour-mark', 'drag', 'ghost', GHOST[editing!.block.kind], { bad }]"
              :style="markStyle(g)"
              aria-hidden="true"
              @pointerdown="grab"
              ><i v-if="g.first && !editing!.block.rerun" class="edge top" data-edge="top"></i
              ><small v-if="g.first"
                >{{ clock(g.from) }}–{{
                  clock(editing!.draft.start + editing!.draft.length)
                }}</small
              ><i v-if="g.last && !editing!.block.rerun" class="edge bottom" data-edge="bottom"></i
            ></span>
          </template>
        </WeekGrid>

        <div class="legend">
          <span><i class="show"></i>Premiere</span>
          <span><i class="rerun"></i>Rerun</span>
          <template v-if="withPlaylists">
            <span><i class="plan"></i>Playlist</span>
            <span v-if="standard"><i class="standard"></i>Empty hours: standard playlist</span>
          </template>
          <span><i class="yours"></i>Yours</span>
        </div>
      </section>

      <div class="side">
        <section class="board-card picked" aria-live="polite" data-tour="pl-add">
          <PlanHourCard
            v-if="planned || editHour"
            :key="editing ? `edit-${blockKey(editing.block)}` : `new-${creating!.id}`"
            v-model:draft="draft"
            :hour="(editHour ?? planned)!"
            :past="!editing && plannedPast"
            :now-plays="nowPlays"
            :can-add-playlist="canAdd"
            :playlists="info?.playlists ?? []"
            :slots="info?.slots ?? []"
            :now="berlin"
            :busy="busy"
            :edit="editing?.block ?? null"
            :monday="monday"
            :booked="shows"
            :sized="!!creating?.sized"
            @mark="onMark"
            @rerun="rerunSet"
            @booked="premiereBooked"
            @slot="addSlot"
            @saved="editSaved"
            @bad="editBad = $event"
            @cancel="closeCard"
          />
          <div v-else-if="picked" class="board-card-head">
            <h2 class="board-card-title">{{ head }}</h2>
          </div>
          <div v-if="!planned && !editing" class="pl-col">
            <p v-if="!picked" class="pl-text">Pick a block to see it here.</p>
            <template v-else>
              <p class="picked-name">{{ pickedName }}</p>
              <dl class="pl-facts">
                <div>
                  <dt>Plays</dt>
                  <dd>{{ plays }}</dd>
                </div>
                <template v-if="picked.show">
                  <div v-if="picked.show.mode_label">
                    <dt>Mode</dt>
                    <dd>{{ picked.show.mode_label }}</dd>
                  </div>
                  <div v-if="picked.show.hosts?.length">
                    <dt>Hosts</dt>
                    <dd>{{ picked.show.hosts.join(', ') }}</dd>
                  </div>
                </template>
                <template v-else-if="picked.rerun">
                  <div>
                    <dt>Rerun</dt>
                    <dd>
                      {{ picked.rerun.number }} of {{ picked.rerun.total }} ·
                      {{ picked.rerun.set_by_host ? 'set by a host' : 'planned by the app' }}
                    </dd>
                  </div>
                  <div>
                    <dt>First aired</dt>
                    <dd>{{ firstAired(picked.rerun) }}</dd>
                  </div>
                </template>
                <template v-else-if="picked.slot">
                  <div v-if="pool">
                    <dt>Picks from</dt>
                    <dd>{{ pool }}</dd>
                  </div>
                  <div>
                    <dt>Repeats</dt>
                    <dd>{{ slotRepeats(picked.slot) }}</dd>
                  </div>
                  <div>
                    <dt>Start</dt>
                    <dd>
                      {{
                        picked.slot.cut
                          ? 'On time, cuts the current track'
                          : 'When the current track ends'
                      }}
                    </dd>
                  </div>
                </template>
              </dl>
              <template v-if="picked.slot">
                <div v-if="!isPast(picked)" class="two">
                  <BaseButton variant="secondary" :disabled="!canChange" @click="startEdit(picked)"
                    ><BoardIcon name="pencil" :size="16" />Edit</BaseButton
                  >
                  <BaseButton
                    variant="secondary"
                    :disabled="!canChange || busy"
                    @click="remove(picked.slot.id)"
                    ><BoardIcon name="close" :size="16" />Remove</BaseButton
                  >
                </div>
                <BaseButton
                  variant="secondary"
                  @click="$router.push(`/playlists/${picked.slot.playlist_id}/when`)"
                  ><BoardIcon name="eye" :size="16" />Open playlist</BaseButton
                >
              </template>
              <p v-else-if="picked.kind === 'standard'" class="pl-text">
                {{
                  standard
                    ? 'Plays because nothing is planned.'
                    : 'Nothing is planned, so the station is off air.'
                }}
              </p>
              <div v-else-if="episodeOf(picked)" class="acts">
                <BaseButton v-if="canEdit(picked)" variant="secondary" @click="startEdit(picked)"
                  ><BoardIcon name="pencil" :size="16" />Edit</BaseButton
                >
                <BaseButton variant="secondary" @click="$router.push(`/shows/${episodeOf(picked)}`)"
                  ><BoardIcon name="eye" :size="16" />Open episode</BaseButton
                >
              </div>
            </template>
          </div>
        </section>
      </div>
    </div>
    <!-- Not over a running help tour: on a first visit the tour opens by itself. -->
    <CalendarAskDialog v-if="asking && !tourStore.step" :show="asking" @close="asking = null" />
  </div>
</template>

<style scoped>
/* The heading is for screen readers only, as on the Dashboard. */
.sr-only {
  position: absolute;
  width: 1px;
  height: 1px;
  overflow: hidden;
  clip: rect(0 0 0 0);
  white-space: nowrap;
}

.filter {
  position: relative;
}

/* The switches hang under Filter, over the week. */
.filters {
  position: absolute;
  top: calc(100% + 6px);
  right: 0;
  z-index: 20;
  display: flex;
  flex-direction: column;
  min-width: 200px;
  padding: 8px;
  border: 1px solid #34344c;
  border-radius: var(--radius-lg);
  background: #0b0b1c;
  box-shadow: 0 8px 24px rgb(0 0 0 / 50%);
}

.filters label {
  display: flex;
  align-items: center;
  gap: 10px;
  min-height: 40px;
  padding: 0 8px;
  color: #e4e4ee;
  font-size: 14px;
  font-weight: 700;
  cursor: pointer;
}

.filters input {
  width: 18px;
  height: 18px;
  margin: 0;
  accent-color: var(--color-primary);
}

.cols > .week {
  flex: 999 1 600px;
  min-width: 0;
}

.cols > .side {
  flex: 1 1 280px;
  align-self: stretch;
  display: flex;
  flex-direction: column;
  gap: var(--spacing-lg);
}

/* On a computer the card sits next to the week and reaches down to its bottom:
   one height whatever it shows, longer content scrolls inside. The 0 basis
   keeps the card from making the row taller than the week. 340px fits the
   seven day buttons of Add to the week. */
@media (min-width: 1000px) {
  .host-page .cols {
    flex-wrap: nowrap;
  }

  .cols > .side {
    flex: 0 0 340px;
  }

  .picked {
    display: flex;
    flex: 1 1 0;
    flex-direction: column;
    min-height: 0;
  }

  .picked .pl-col {
    flex: 1 1 auto;
    min-height: 0;
    overflow-y: auto;
  }
}

.week-head {
  flex-wrap: wrap;
}

.pager {
  display: flex;
  gap: 10px;
}

.small {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  min-width: 44px;
  height: 36px;
  padding: 0 12px;
  border: 1px solid #2a2a42;
  border-radius: var(--radius-lg);
  background: none;
  color: #eee;
  font: 700 13px var(--font-ui);
  cursor: pointer;
}

.small:hover {
  background: #151530;
}

.shows-error {
  padding: 12px 16px 0;
}

.block {
  position: absolute;
  right: 3px;
  left: 3px;
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 1px;
  padding: 6px 7px;
  overflow: hidden;
  border-radius: 6px;
  font-family: var(--font-ui);
  text-align: left;
  cursor: pointer;
}

.block.tight {
  padding-block: 2px;
}

.block span {
  overflow-wrap: anywhere;
  font-size: 13px;
  font-weight: 700;
  line-height: 1.2;
}

.block small {
  font: 700 11px/1.3 var(--font-family);
}

.plan {
  border: 1px solid #463790;
  background: #463790;
  color: #fff;
}

.standard {
  border: 1px dashed #5c5c78;
  background: repeating-linear-gradient(135deg, #17172c 0 6px, #111124 6px 12px);
  color: #d0d0dc;
}

/* A premiere is light: the first play of an episode. */
.show {
  border: 1px solid #e8e8f4;
  background: #e8e8f4;
  color: #10101e;
}

.rerun {
  border: 1.5px dashed #7ea2ff;
  background: #121a36;
  color: #fff;
}

/* Past hours and blocks: less bright, still there to click. */
.block.past,
.line.past {
  opacity: 0.5;
}

/* The clicked free hour: yellow; with a form open it grows to the form's
   length and takes the look of its kind. */
.hour-mark {
  position: absolute;
  right: 3px;
  left: 3px;
  z-index: 2;
  overflow: hidden;
  border: 2px solid var(--color-primary);
  border-radius: 6px;
  background: rgb(255 236 68 / 16%);
  color: #fff;
  pointer-events: none;
}

.hour-mark.premiere {
  background: #e8e8f4;
  color: #10101e;
}

.hour-mark.rerun {
  border: 1.5px dashed #7ea2ff;
  background: #121a36;
  box-shadow: 0 0 0 2px var(--color-primary);
}

.hour-mark.playlist {
  background: #463790;
}

.hour-mark.past {
  opacity: 0.55;
}

/* A new item and an edited one can be dragged. */
.hour-mark.drag {
  cursor: grab;
  pointer-events: auto;
  touch-action: none;
  user-select: none;
}

/* Edit mode: the item as it will be, white dashed. */
.hour-mark.ghost {
  z-index: 3;
  border: 2px dashed #fff;
  box-shadow: none;
}

/* A premiere is light: its white line goes around it. */
.hour-mark.ghost.premiere {
  border-color: #10101e;
  outline: 2px dashed #fff;
  outline-offset: 1px;
}

.hour-mark.bad,
.hour-mark.ghost.bad {
  border-color: var(--color-danger, #f87171);
  background: rgb(248 113 113 / 30%);
}

.drag .edge {
  position: absolute;
  right: 0;
  left: 0;
  height: 8px;
  cursor: ns-resize;
}

.drag .edge.top {
  top: 0;
}

.drag .edge.bottom {
  bottom: 0;
}

/* The edited item where it was: hidden while its draft shows. */
.block.moving {
  visibility: hidden;
}

.hour-mark small {
  display: block;
  margin: 3px 6px;
  font: 700 11px/1.25 var(--font-family);
}

/* Off air: an empty hour without a standard playlist looks empty. */
.block.off {
  border-color: transparent;
  background: none;
}

/* The host's own premieres and reruns. */
.mine,
.legend i.yours {
  outline: 2px solid var(--color-primary);
  outline-offset: -2px;
}

.legend i.yours {
  background: none;
}

.block[aria-pressed='true'],
.line[aria-pressed='true'] {
  outline: 2px solid #fff;
  outline-offset: -1px;
}

.line {
  display: flex;
  align-items: center;
  gap: 10px;
  width: 100%;
  min-height: 52px;
  padding: 6px 12px;
  border-radius: var(--radius-lg);
  font-family: var(--font-ui);
  text-align: left;
  cursor: pointer;
}

.line-time {
  flex: none;
  width: 96px;
  font: 700 13px var(--font-family);
}

.line b {
  flex: 1;
  min-width: 0;
  overflow-wrap: anywhere;
  font-size: 16px;
}

.line small {
  font-size: 13px;
}

.legend {
  display: flex;
  flex-wrap: wrap;
  gap: 8px 20px;
  padding: 12px 16px;
  border-top: 1px solid #2a2a42;
  color: #c8c8d4;
  font-size: 13px;
}

.legend span {
  display: inline-flex;
  align-items: center;
  gap: 8px;
}

.legend i {
  width: 18px;
  height: 14px;
  border-radius: 3px;
}

.picked-name {
  margin: 0;
  overflow-wrap: anywhere;
  color: #fff;
  font: 700 24px/1.15 var(--font-family);
}

.two {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 10px;
}

/* Edit and Open episode share the row; alone, Open episode takes it. */
.acts {
  display: grid;
  grid-auto-columns: 1fr;
  grid-auto-flow: column;
  gap: 10px;
}

.host-page .two .base-button {
  padding: 0 8px;
}
</style>

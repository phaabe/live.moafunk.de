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
  type Playlist,
  type PlaylistSlot,
  type ShowDetail,
  type WeekRerun,
} from '../api';
import { episodeDay } from '../episodeRow';
import { useAuthStore } from '../stores/auth';
import { useTourStore } from '../stores/tour';
import { usePlaylists } from '../composables/usePlaylists';
import BoardIcon from '../components/BoardIcon.vue';
import CalendarAskDialog from '../components/calendar/CalendarAskDialog.vue';
import WeekGrid from '../components/playlists/WeekGrid.vue';
import PlanHourCard from '../components/timetable/PlanHour.vue';
import TimeCard from '../components/timetable/TimeCard.vue';
import { editOff } from '../components/timetable/timeCard';
import {
  aheadHour,
  dragged,
  markParts,
  snapHour,
  spanned,
  timeOf,
  whenOf,
  type Draft,
  type Edge,
  type PlanHour,
  type PlanKind,
} from '../components/timetable/plan';
import {
  blockStart,
  pickOf,
  slotLabel,
  targetText,
  variantColor,
} from '../components/playlists/variants';
import {
  addDays,
  blockKey,
  blockTime,
  clock,
  minutes,
  mondayOf,
  weekBlocks,
  DAYS,
  type Block,
  type SlotSave,
} from '../components/playlists/weekPlan';

// Flow screen `schedule` (rev 126): everything on air in seven days with 24
// hours. Pink = a Show (bright: an episode, dark: a replay), violet = a
// playlist, each with its icon (rev 148); the standard playlist's empty hours
// striped (empty when off air, the default). Yellow edge = the host's own,
// white edge = picked, dashed = planned or edited now. In the code an episode
// is a premiere or show, a replay a rerun. Filter (rev 128) opens four
// switches that say what the week shows. A click on a block shows it in the
// card on the right; a click on a free spot marks its full hour and the card
// shows Plan this hour (rev 131), a drag over free hours marks them. Edit on
// a premiere, a rerun or a playlist time changes it in the same card (rev
// 134). The new item and the edited one can be dragged in the week, in steps
// of 1 h, and the card follows. Open playlist goes to its page. Past hours and
// blocks are less bright and read-only. On phones one day as a list. On a
// computer the week fits the window.
//
// With `only` it is When it plays on that playlist's page (flow screen
// `playlist-when`, rev 149): its times stand out and name what plays, the
// rest is dimmed. A click on its own time opens the edit card, on a free hour
// the card for a new time; another playlist or a premiere opens Taken by.

const props = defineProps<{
  only?: Playlist;
  /** The playlist page's own state: both show the same after a change. */
  store?: ReturnType<typeof usePlaylists>;
  /** The card for a new time opens at once (Book schedule on a Playlists card). */
  startAdding?: boolean;
}>();
const emit = defineEmits<{
  /** `only`: a click on a time that is not its own, and the date it starts. */
  taken: [block: Block, date: string];
}>();

const auth = useAuthStore();
/** Without playlists on the server: no Playlists switch, no playlist in the week. */
const withPlaylists = !!auth.user?.playlists;
const { info, error, change, berlin, canChange } =
  props.store ?? usePlaylists({ enabled: withPlaylists });
const isOwn = (b: Block) => !!props.only && b.slot?.playlist_id === props.only.id;

// ---------- what the week shows ----------
const FILTERS_KEY = props.only ? 'playlist_when_filters' : 'schedule_filters';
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
/** Only once: the free hours are known when the first week is there. */
let starting = props.startAdding;
watch(
  monday,
  (from) => {
    shows.value = [];
    reruns.value = [];
    const loaded = Promise.all([loadReruns(from), loadShows(from)]);
    if (starting) void loaded.then(addTime);
    starting = false;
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
  const slots = info.value?.slots ?? [];
  const ours = <T extends { mine?: boolean }>(list: T[]) =>
    f.mine ? list.filter((x) => x.mine) : list;
  const blocks = weekBlocks(
    monday.value,
    playlistsShown.value ? slots : slots.filter((s) => s.playlist_id === props.only?.id),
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
/** On its own page a time names what plays: "Late night", or for random its pick. */
const ownPick = (b: Block) => pickOf(b.slot!, playlistOf(b), blockStart(b, monday.value));
const nameOf = (b: Block) =>
  b.show
    ? (b.show.name ?? 'Show')
    : b.rerun
      ? b.rerun.name
      : isOwn(b)
        ? (ownPick(b)?.name ?? targetText(b.slot!, playlistOf(b)))
        : b.slot
          ? planName(b, b.slot)
          : (standard.value?.name ?? '');
/** The dot of its own times: the variant's color, a ring for all tracks or more than one variant. */
function dotColor(b: Block) {
  const { target, variant_ids: ids } = b.slot!;
  const id = ownPick(b)?.id ?? (target === 'variants' && ids.length === 1 ? ids[0] : null);
  return id === null ? 'transparent' : variantColor(playlistOf(b)!, id);
}
const KIND = computed(() => ({
  plan: 'Playlist',
  standard: standard.value ? 'Standard' : 'Off air',
  show: 'Episode',
  rerun: 'Replay',
}));
const ICON = { plan: 'music', standard: 'music', show: 'mic', rerun: 'repeat' } as const;
const labelOf = (b: Block) =>
  isOwn(b)
    ? `${DAYS[b.day]} ${blockTime(b)} ${nameOf(b)}`
    : `${KIND.value[b.kind]}: ${nameOf(b) || 'nothing plays'}, ${DAYS[b.day]} ${blockTime(b)}`;
const mine = (b: Block) => !!(b.show?.mine || b.rerun?.mine);
/** On a playlist's page: everything that plays and is not its own. */
const isOther = (b: Block) => !!props.only && b.kind !== 'standard' && !isOwn(b);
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
  // On a playlist's page the border of the page's card is under the week.
  const below =
    ((main && parseFloat(getComputedStyle(main).paddingBottom)) || 0) + (props.only ? 1 : 0);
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
/** The other weekdays of a playlist time with a rhythm (0 = Monday): the week shows copies there. */
const copies = ref<number[]>([]);
/** The form open in Plan this hour: the mark takes its look. */
const markKind = ref<PlanKind | null>(null);
const day = ref(0);
const all = computed(() => [...days.value.flatMap((d) => d.items), ...fullDays.value.flat()]);
const picked = computed(() => all.value.find((b) => blockKey(b) === pickedKey.value) ?? null);
const blockNow = () => {
  const minute = berlin.value.minute % 1440;
  return days.value[today.value]?.items.find((b) => b.from <= minute && minute < b.to);
};
/** The week moved with the draft (a day chip in another week): the card stays. */
let follow = false;
/** This week starts with what plays now, unless that is a free hour; another week with nothing. */
function selectStart() {
  if (follow) {
    follow = false;
    day.value = Math.floor((held()?.draft.start ?? 0) / 1440);
    return;
  }
  const now = props.only ? null : blockNow();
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
  if (b.kind !== 'standard') return pick(b);
  const el = e?.currentTarget as HTMLElement | undefined;
  plan(b, e && el ? e.clientY - el.getBoundingClientRect().top : 0);
}
/**
 * A block that plays: the card shows it. On a playlist's page its own time
 * opens its form at once, another one opens Taken by; a rerun has no choices.
 */
function pick(b: Block) {
  if (isOther(b) && !b.rerun) {
    pickedKey.value = null;
    emit('taken', b, b.show?.date ?? blockStart(b, monday.value));
    return;
  }
  pickedKey.value = blockKey(b);
  if (isOwn(b) && !pickedOff.value) startEdit(b);
}
/**
 * Marks the free hour `y` px down in block `b` as a new item; its draft, or
 * null. A click on an hour that has begun, in a free time that is still on
 * (a tap on the free block of now on a phone), marks the first full hour
 * ahead: its Time and Length can still change. A drag keeps the pressed hour.
 */
function plan(b: Block, y: number, sized = false): Draft | null {
  let from = snapHour(b.from, b.to, b.from + (y / hour.value) * 60);
  const there = fullDays.value[b.day].find((x) => x.from <= from && from < x.to);
  if (!there || there.kind !== 'standard') {
    if (there) pick(there);
    else pickedKey.value = null;
    return null;
  }
  if (!sized) from = aheadHour(from, there.to, nowInWeek.value - b.day * 1440);
  pickedKey.value = null;
  editBad.value = false;
  markKind.value = null;
  const draft = { start: b.day * 1440 + from, length: Math.min(60, there.to - from) };
  creating.value = { id: ++plans, draft, sized };
  return draft;
}
/** Add time: the next free full hour, from now on or in the week on view; a full week moves on. */
function addTime() {
  if (nowInWeek.value >= 7 * 1440) toWeek(0);
  let at = nextHour();
  if (!at) {
    toWeek(weeks.value + 1);
    at = nextHour();
  }
  if (!at) return;
  closeCard();
  day.value = at.b.day;
  plan(at.b, ((at.from - at.b.from) / 60) * hour.value);
}
function nextHour() {
  for (const b of fullDays.value.flat()) {
    const from = Math.max(b.from, Math.ceil((nowInWeek.value - b.day * 1440) / 60) * 60);
    if (b.kind === 'standard' && Math.ceil(from / 60) * 60 + 60 <= b.to) return { b, from };
  }
  return null;
}
/** Another week, and the card stays. */
function toWeek(w: number) {
  follow = true;
  weeks.value = w;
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
/** The draft on the other weekdays of a playlist time with a rhythm, one part per day. */
const copyParts = (d: number) => {
  const t = held();
  if (!t) return [];
  const from = ((t.draft.start % 1440) + 1440) % 1440;
  return copies.value
    .flatMap((c) => {
      const start = c * 1440 + from;
      return markParts(start, start + t.draft.length).map((m, i) => ({
        ...m,
        first: i === 0,
        end: start + t.draft.length,
        past: start < nowInWeek.value,
      }));
    })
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
    if (!t || !d) return;
    const shift = Math.floor(d.start / (7 * 1440));
    if (shift) {
      follow = true;
      weeks.value += shift;
      d = { ...d, start: d.start - shift * 7 * 1440 };
    }
    t.draft = d;
  },
});
function startEdit(b: Block) {
  const was = timeOf(b, monday.value);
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
  // A playlist time moves with all its days: the copies show the others.
  return same && (!!e.block.slot || (at >= e.was.start && at < e.was.start + e.was.length));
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
function closeCard() {
  copies.value = [];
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

/** The picked item: still to come, on now or over (flow rev 138). */
const pickedWhen = computed(() => {
  const b = picked.value;
  return b && b.kind !== 'standard' ? whenOf(b, monday.value, nowInWeek.value) : null;
});
/** Why Edit is grey: over, on air, or not this person's to change. A rerun
 *  only its hosts change, admins too (they add themselves as a host first). */
const pickedOff = computed(() => {
  const b = picked.value;
  if (!b || !pickedWhen.value) return null;
  const may = b.slot ? canChange.value : b.rerun ? mine(b) : auth.isAdmin || mine(b);
  return editOff(b, pickedWhen.value, may);
});
/** On a playlist's page: what the card says while no form is open. */
const idleText = computed(() => {
  const name = props.only?.name;
  const b = picked.value;
  if (b?.rerun) return `A replay goes first. ${name} plays around it.`;
  if (b && isOwn(b) && pickedOff.value) return pickedOff.value;
  return `Click a free hour to plan ${name} there. Click a ${name} time to change it.`;
});

// ---------- changes ----------
const busy = ref(false);

/** Remove in Edit playlist time: the time is gone with all its days, nothing is picked. */
async function remove(id: number) {
  busy.value = true;
  if (await change(() => playlistsApi.removeSlot(id))) {
    closeCard();
    pickedKey.value = null;
  }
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
  <div ref="page" :class="only ? 'embedded' : 'host-page'">
    <h1 v-if="!only" class="sr-only">Timetable</h1>
    <p v-if="error && !only" class="field-error" role="alert">{{ error }}</p>
    <div v-if="info || !withPlaylists" class="cols">
      <section ref="weekCard" class="board-card week" data-tour="pl-week">
        <div class="board-card-head week-head">
          <h2 class="board-card-title">
            {{ episodeDay(monday).slice(3) }}–{{ episodeDay(addDays(monday, 6)).slice(3) }}
          </h2>
          <router-link v-if="only" :to="{ name: 'schedule' }" class="pl-link"
            >Timetable<BoardIcon name="chevron" :size="14"
          /></router-link>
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
                <label><input v-model="filters.premieres" type="checkbox" />Episodes</label>
                <label><input v-model="filters.reruns" type="checkbox" />Replays</label>
                <label v-if="withPlaylists"
                  ><input v-model="filters.playlists" type="checkbox" />{{
                    only ? 'Other playlists' : 'Playlists'
                  }}</label
                >
                <label v-if="!only"
                  ><input v-model="filters.mine" type="checkbox" />Only mine</label
                >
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
        <p v-if="rerunsError" class="field-error shows-error">Could not load the replays.</p>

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
                  short: px(b) < 20,
                  mine: !only && mine(b),
                  other: isOther(b),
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
              <span
                ><i
                  v-if="isOwn(b)"
                  class="dot"
                  :style="{ background: dotColor(b) }"
                  aria-hidden="true"
                ></i
                ><BoardIcon v-else-if="px(b) < 42 && !isOff(b)" :name="ICON[b.kind]" :size="11" />{{
                  nameOf(b)
                }}</span
              ><small v-if="px(b) >= 42 && !isOff(b)"
                ><BoardIcon v-if="!only" :name="ICON[b.kind]" :size="11" />{{ blockTime(b) }}</small
              >
            </button>
          </template>
          <template #line="{ item: b }">
            <button
              type="button"
              :class="[
                'line',
                b.kind,
                { mine: !only && mine(b), other: isOther(b), off: isOff(b), past: isPast(b) },
              ]"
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
            <span
              v-for="c in copyParts(d)"
              :key="`c${c.from}`"
              :class="[
                'hour-mark',
                'copy',
                editing ? GHOST[editing.block.kind] : markKind,
                { past: c.past, bad },
              ]"
              :style="markStyle(c)"
              aria-hidden="true"
              ><small v-if="c.first">{{ clock(c.from) }}–{{ clock(c.end) }}</small></span
            >
          </template>
        </WeekGrid>

        <div v-if="only" class="legend">
          <span
            ><i class="plan"><BoardIcon :name="ICON.plan" :size="13" /></i>{{ only.name }}</span
          >
          <span
            ><i class="plan other"><BoardIcon :name="ICON.plan" :size="13" /></i>Other
            playlists</span
          >
          <span
            ><i class="show other"><BoardIcon :name="ICON.show" :size="13" /></i>Episode</span
          >
          <span
            ><i class="rerun other"><BoardIcon :name="ICON.rerun" :size="13" /></i>Replay</span
          >
          <span v-if="standard"
            ><i class="standard"><BoardIcon :name="ICON.standard" :size="13" /></i>Empty hours:
            standard playlist</span
          >
        </div>
        <div v-else class="legend">
          <span
            ><i class="show"><BoardIcon :name="ICON.show" :size="13" /></i>Episode</span
          >
          <span
            ><i class="rerun"><BoardIcon :name="ICON.rerun" :size="13" /></i>Replay</span
          >
          <template v-if="withPlaylists">
            <span
              ><i class="plan"><BoardIcon :name="ICON.plan" :size="13" /></i>Playlist</span
            >
            <span v-if="standard"
              ><i class="standard"><BoardIcon :name="ICON.standard" :size="13" /></i>Empty hours:
              standard playlist</span
            >
          </template>
          <span><i class="yours"></i>Yours</span>
          <span><i class="picked-key"></i>Picked</span>
        </div>
      </section>

      <div class="side">
        <section
          :class="[
            'board-card',
            'picked',
            {
              rerun: !planned && !editing && picked?.kind === 'rerun',
              'on-air': !planned && !editing && !!picked?.show && pickedWhen === 'now',
            },
          ]"
          aria-live="polite"
          data-tour="pl-add"
        >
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
            :only="only?.id"
            @mark="onMark"
            @rerun="rerunSet"
            @booked="premiereBooked"
            @slot="addSlot"
            @saved="editSaved"
            @bad="editBad = $event"
            @remove="remove(editing!.block.slot!.id)"
            @copies="copies = $event"
            @cancel="closeCard"
          />
          <template v-else-if="only">
            <div class="board-card-head">
              <h2 class="board-card-title">Plan {{ only.name }}</h2>
            </div>
            <div class="pl-col">
              <p class="pl-text">{{ idleText }}</p>
              <BaseButton :disabled="!canAdd" @click="addTime"
                ><BoardIcon name="plus" :size="16" />Add time</BaseButton
              >
            </div>
          </template>
          <TimeCard
            v-else-if="picked && pickedWhen"
            :key="blockKey(picked)"
            :block="picked"
            :when="pickedWhen"
            :monday="monday"
            :now="nowInWeek"
            :today="berlin.date"
            :playlist="picked.slot ? playlistOf(picked) : undefined"
            :slots="info?.slots ?? []"
            :edit-off="pickedOff"
            @edit="startEdit(picked)"
          />
          <div v-else class="pl-col">
            <p class="pl-text">
              {{
                !picked
                  ? 'Pick a block to see it here.'
                  : standard
                    ? 'Plays because nothing is planned.'
                    : 'Nothing is planned, so the station is off air.'
              }}
            </p>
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

/* A playlist's page: on phones the link stays next to the dates. */
.week-head > .pl-link {
  margin-left: auto;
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

/* A short block keeps the name on one line, so the icon and the time stay visible. */
.block.tight span {
  max-width: 100%;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

/* An hour in a low window: one small line, so the name is not cut. */
.block.short {
  justify-content: center;
  padding-block: 0;
}

.block.short span {
  font-size: 11px;
  line-height: 1;
}

.block small {
  font: 700 11px/1.3 var(--font-family);
}

.block svg {
  flex: none;
  margin-right: 4px;
  vertical-align: -1px;
}

.plan {
  border: 1px solid #463790;
  background: #463790;
  color: #fff;
}

.standard {
  border: 1px solid #5c5c78;
  /* See-through: the hour lines show behind it. */
  background: repeating-linear-gradient(135deg, rgb(255 255 255 / 3%) 0 6px, transparent 6px 12px);
  color: #d0d0dc;
}

/* Pink is a Show: bright the first time, dark when it plays again. */
.show {
  border: 1px solid var(--color-show);
  background: var(--color-show);
  color: var(--color-show-text);
}

/* Not the side card, which has the class too. */
:is(.block, .line, .legend i).rerun {
  border: 1px solid var(--color-show);
  background: var(--color-replay-bg);
  color: var(--color-replay-text);
}

/* A playlist's page: the rest of the station is quiet. */
.other {
  opacity: 0.6;
}

.dot {
  display: inline-block;
  width: 8px;
  height: 8px;
  margin-right: 6px;
  border: 1px solid #fff;
  border-radius: 50%;
}

/* Past hours and blocks: less bright, still there to click. */
.block.past,
.line.past {
  opacity: 0.5;
}

/* The clicked free hour: a white edge, as on a picked block. With a form open
   it grows to the form's length and takes the color of its kind; a new or
   edited item has a dashed edge. */
.hour-mark {
  position: absolute;
  right: 3px;
  left: 3px;
  z-index: 2;
  overflow: hidden;
  border: 2px solid #fff;
  border-radius: 6px;
  background: rgb(255 255 255 / 10%);
  color: #fff;
  pointer-events: none;
}

/* Pink is bright: its white line goes around it. */
.hour-mark.premiere {
  border-color: var(--color-show);
  outline: 2px dashed #fff;
  outline-offset: 1px;
  background: var(--color-show);
  color: var(--color-show-text);
}

.hour-mark.rerun {
  border-style: dashed;
  background: var(--color-replay-bg);
}

.hour-mark.playlist {
  border-style: dashed;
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

/* Edit mode: the item as it will be. */
.hour-mark.ghost {
  z-index: 3;
}

.hour-mark.bad {
  color: #fff;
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

/* The host's own episodes and replays: the pink edge stays inside the yellow one. */
.mine {
  outline: 2px solid var(--color-primary);
  outline-offset: -2px;
  box-shadow:
    inset 0 0 0 2px #0f0f23,
    inset 0 0 0 3px var(--color-show);
}

/* The dark ring parts the white edge from a bright block. */
.block[aria-pressed='true'],
.line[aria-pressed='true'] {
  outline: 2px solid #fff;
  outline-offset: -2px;
  box-shadow: inset 0 0 0 3px #0f0f23;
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
  display: inline-flex;
  align-items: center;
  justify-content: center;
  box-sizing: border-box;
  width: 24px;
  height: 18px;
  border-radius: 4px;
}

.legend i.yours,
.legend i.picked-key {
  width: 18px;
  height: 14px;
  border: 2px solid var(--color-primary);
}

.legend i.picked-key {
  border-color: #fff;
}

/* On a playlist's page it is the lower part of the page's card, under the tabs. */
.host-page .embedded .cols {
  gap: 0;
}

.host-page .embedded .week {
  border: 0;
  border-radius: 0;
}

/* Under the week the card takes the whole width: no frame in a frame. */
@media (max-width: 999px) {
  .host-page .embedded .picked {
    border-width: 1px 0 0;
    border-radius: 0;
  }
}

@media (min-width: 1000px) {
  .embedded .side {
    padding: 12px;
  }

  .host-page .embedded .week {
    border-right: 1px solid #2a2a42;
  }

  .embedded .cols > .side {
    flex-basis: 384px;
  }
}

/* The picked block's look: a replay pink, an episode on air yellow. */
.host-page .picked.rerun {
  border-color: var(--color-show);
}

.host-page .picked.on-air {
  border-color: var(--color-primary);
}
</style>

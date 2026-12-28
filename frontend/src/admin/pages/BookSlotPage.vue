<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from 'vue';
import { useRoute, useRouter } from 'vue-router';
import { BaseButton } from '@shared/components';
import {
  seriesApi,
  type BookedTime,
  type Series,
  type SlotProposal,
  type UploadedSet,
} from '../api';
import { episodeDay, setLength } from '../episodeRow';
import { currentReplaceTarget, type ReplaceTarget } from '../replaceFile';
import { useAuthStore } from '../stores/auth';
import { initials, rhythmText } from '../components/show-page/showPage';
import BookMonth from '../components/BookMonth.vue';
import TimeSpinners, { LENGTHS } from '../components/TimeSpinners.vue';
import {
  addDays,
  berlinNow,
  bookedWindows,
  clash,
  dayNumber,
  DAY_MINUTES,
  hhmm,
  nextFullHour,
  parseHhmm,
  problemOf,
  takeOverOf,
  windowOf,
} from '../bookSlot';

// Flow screens (rev 63, Length rev 141): `book-slot` (the Proposals view), `book-calendar`
// (the Calendar view), `book-now` (the Now card) and `upload` (Upload your set
// or Replace file: ?mode=prerecorded with the booked episode in the history
// state). Pre-recorded books without the set; the host uploads it later.

const route = useRoute();
const router = useRouter();
const auth = useAuthStore();

const slug = computed(() => String(route.params.slug));

const series = ref<Series | null>(null);
/** Upload your set: the booked episode keeps its day and time, only the file changes. */
const replacing = ref<ReplaceTarget | null>(null);
const proposals = ref<SlotProposal[]>([]);
const booked = ref<BookedTime[]>([]);
const error = ref<string | null>(null);
const booking = ref(false);
const fileInput = ref<HTMLInputElement | null>(null);
const dragging = ref(false);
const uploading = ref(false);
const progress = ref(0);
const uploaded = ref<UploadedSet | null>(null);

/** Berlin wall clock; the Now card and "is it over" follow it. */
const clock = ref(berlinNow());
let tick: ReturnType<typeof setInterval> | undefined;
onMounted(() => {
  tick = setInterval(() => (clock.value = berlinNow()), 15_000);
});
onUnmounted(() => clearInterval(tick));
const today = computed(() => clock.value.date);
const nowAt = computed(() => dayNumber(today.value) * DAY_MINUTES + clock.value.minute);

const view = ref<'proposals' | 'calendar'>('proposals');
/** No default: Book waits until the host picks one. */
const mode = ref<'live' | 'prerecorded' | null>(null);
/** The pick: a day and a start minute, or Now; and a length in minutes. */
const pickedNow = ref(false);
const date = ref(clock.value.date);
const start = ref(0);
/** No default either: no pick sets a length, the host picks one. */
const length = ref<number | null>(null);

const startDate = computed(() => (pickedNow.value ? today.value : date.value));
const startMinute = computed(() => (pickedNow.value ? clock.value.minute : start.value));
// Without a length only the start counts (the day list marks a start inside a show).
const span = computed(() => windowOf(startDate.value, startMinute.value, length.value ?? 0));
const takenWindows = computed(() => bookedWindows(booked.value.filter((b) => !b.take_over)));
/** Idle shows (booked, not on air for 10 min) don't block: Book asks first. */
const idleWindows = computed(() => bookedWindows(booked.value.filter((b) => b.take_over)));

const problem = computed(() =>
  replacing.value || !length.value
    ? null
    : problemOf(span.value, nowAt.value, pickedNow.value, takenWindows.value, episodeDay)
);
const takeOver = computed(() =>
  replacing.value || !length.value || problem.value
    ? null
    : takeOverOf(span.value, idleWindows.value)
);
/** Book asked "Book over it?"; a pick off the idle show drops the question. */
const confirming = ref(false);
watch(
  () => !!takeOver.value,
  (on) => {
    if (!on) confirming.value = false;
  }
);
// A new pick drops the server's last "no".
watch([date, start, length, pickedNow, mode], () => (error.value = null));
const canBook = computed(() => !booking.value && !!mode.value && !!length.value && !problem.value);
/** What Book still waits for, as the status names it. */
const todo = computed(() =>
  [length.value ? '' : 'a length', mode.value ? '' : 'Live or Pre-recorded']
    .filter(Boolean)
    .join(' and ')
);
/** A click on the grey Book marks what is missing. */
const asked = ref(false);
const bookText = computed(() =>
  pickedNow.value ? 'Start show now' : `Book ${episodeDay(date.value)} · ${hhmm(start.value)}`
);

// ─── Proposals ──────────────────────────────────────────────────────────────

/** A proposal is a day and a start; its end is not shown and sets no length. */
const startOf = (p: SlotProposal) => parseHhmm(p.start_time) ?? 0;

const cards = computed(() =>
  proposals.value.map((p) => {
    const at = new Date(`${p.date}T12:00:00Z`);
    const time = p.start_time;
    return {
      p,
      key: `${p.date} ${p.start_time}`,
      weekday: episodeDay(p.date).slice(0, 2),
      num: at.getUTCDate(),
      month: at.toLocaleDateString('en-GB', { month: 'short', timeZone: 'UTC' }),
      time,
      label: `${episodeDay(p.date)} · ${time} · ${p.tag}`,
      on: !pickedNow.value && date.value === p.date && start.value === startOf(p),
    };
  })
);
const proposedDates = computed(() => proposals.value.map((p) => p.date));
const busyDates = computed(() => booked.value.map((b) => b.date));

function pickNow() {
  pickedNow.value = true;
  mode.value = 'live';
}
function pickProposal(p: SlotProposal) {
  pickedNow.value = false;
  date.value = p.date;
  start.value = startOf(p);
}
/** Bottom bar's Length: − the length +, empty at first; + starts at the shortest. */
function stepLength(longer: boolean) {
  const l = length.value ?? 0;
  const to = longer ? LENGTHS.find(([m]) => m > l) : [...LENGTHS].reverse().find(([m]) => m < l);
  if (to) length.value = to[0];
}
const lengthName = computed(() => LENGTHS.find(([m]) => m === length.value)?.[1] ?? 'Pick');
const shortest = LENGTHS[0][0];
const longest = LENGTHS[LENGTHS.length - 1][0];
function chooseMode(m: 'live' | 'prerecorded') {
  mode.value = m;
  // Now is for Live only; picking it again picks Live.
  if (m === 'prerecorded') pickedNow.value = false;
}
function openView(v: 'proposals' | 'calendar') {
  view.value = v;
  if (v === 'calendar') pickedNow.value = false;
}

// ─── Calendar ───────────────────────────────────────────────────────────────

/** A proposed day takes its proposal's start; another day keeps the start, and
 * today with a start that is over moves to the next full hour. */
function pickDay(d: string) {
  const p = proposals.value.find((x) => x.date === d);
  if (p) return pickProposal(p);
  pickedNow.value = false;
  date.value = d;
  if (d === today.value && start.value <= clock.value.minute) {
    const next = nextFullHour(clock.value);
    date.value = next.date;
    start.value = next.minute;
  }
}
function setStart(s: number) {
  pickedNow.value = false;
  start.value = s;
}

/** The picked day's shows by start time, with the pick itself. */
const dayRows = computed(() => {
  const from = dayNumber(date.value) * DAY_MINUTES;
  const to = from + DAY_MINUTES;
  const others = booked.value.flatMap((b) => {
    const [w] = bookedWindows([b]);
    if (!w || w[0] >= to || (w[1] <= from && w[0] < from)) return [];
    const note = w[0] < from ? 'Started the day before' : w[1] > to ? 'Ends the next day' : '';
    return [
      {
        at: w[0],
        time: b.end_time ? `${b.start_time}–${b.end_time}` : b.start_time,
        meta: [b.name ?? 'Another show', note].filter(Boolean).join(' · '),
        mine: false,
        bad: false,
      },
    ];
  });
  const bad = !!clash(bookedWindows(booked.value), span.value);
  const pick = {
    at: span.value[0],
    time: length.value
      ? `${hhmm(start.value)}–${hhmm(start.value + length.value)}`
      : hhmm(start.value),
    meta: `${series.value?.name ?? ''} · ${bad ? 'Overlaps another show' : 'your pick'}`,
    mine: true,
    bad,
  };
  return { others: others.length, rows: [...others, pick].sort((a, b) => a.at - b.at) };
});

// ─── Load ───────────────────────────────────────────────────────────────────

/** Months ("YYYY-MM") whose booked times are loaded. */
const loadedMonths = new Set<string>();

/** Booked times of one month (and the day before it: a show may pass midnight). */
async function loadMonth(first: string, last: string, again = false) {
  const month = first.slice(0, 7);
  if (loadedMonths.has(month) && !again) return;
  const before = addDays(first, -1);
  const inRange = (b: BookedTime) => b.date >= before && b.date <= last;
  const times = (await seriesApi.bookedTimes(first, last)).times.filter(inRange);
  booked.value = [...booked.value.filter((b) => !inRange(b)), ...times];
  loadedMonths.add(month);
}
function monthOf(d: string): [string, string] {
  const first = `${d.slice(0, 7)}-01`;
  const next = new Date(Date.UTC(Number(d.slice(0, 4)), Number(d.slice(5, 7)), 1));
  return [first, addDays(next.toISOString().slice(0, 10), -1)];
}
function onMonth(first: string, last: string) {
  loadMonth(first, last).catch((e) => {
    error.value = e instanceof Error ? e.message : 'Could not load the booked times';
  });
}

/** The first pick: a free date from the Show page (?date=) opens Calendar on
 * it; else the proposal the server picked; else the next full hour. A rhythm
 * Show starts at its rhythm time. The length stays empty, also with a rhythm. */
function preset(found: Series) {
  const q = route.query.date;
  const askedDate = typeof q === 'string' && /^\d{4}-\d{2}-\d{2}$/.test(q) ? q : null;
  const next = nextFullHour(clock.value);
  const rStart = found.rhythm ? parseHhmm(found.rhythm.start_time) : null;
  date.value = next.date;
  start.value = rStart ?? next.minute;
  length.value = null;
  if (askedDate) {
    view.value = 'calendar';
    pickDay(askedDate);
    return;
  }
  const p = proposals.value.find((x) => x.picked) ?? proposals.value[0];
  if (p) pickProposal(p);
  else if (rStart !== null) start.value = next.minute;
}

async function load() {
  error.value = null;
  uploaded.value = null;
  pickedNow.value = false;
  confirming.value = false;
  view.value = 'proposals';
  try {
    const found = await seriesApi.get(slug.value);
    // Another host's Show is read-only: its page, not Book Slot. Admins
    // book every Show (Timetable · Premiere, Book Slot ›).
    if (!found || (found.can_edit === false && !auth.isAdmin)) {
      await router.replace(found ? `/shows/${found.slug}` : '/shows');
      return;
    }
    const prerecorded = route.query.mode === 'prerecorded';
    replacing.value = prerecorded ? currentReplaceTarget(router) : null;
    mode.value = prerecorded ? 'prerecorded' : null;
    asked.value = false;
    if (!replacing.value) {
      proposals.value = (await seriesApi.proposals(found.slug)).proposals;
      preset(found);
      const months = new Set(
        [today.value, date.value, ...proposedDates.value].map((d) => d.slice(0, 7))
      );
      await Promise.all([...months].map((m) => loadMonth(...monthOf(`${m}-01`))));
    }
    // Shown once the first pick is set.
    series.value = found;
  } catch (e) {
    error.value = e instanceof Error ? e.message : 'Could not load the show';
  }
}

// Replace file opens the same path with ?mode=prerecorded.
watch(() => route.fullPath, load, { immediate: true });

const rhythmLine = computed(() =>
  series.value?.rhythm ? rhythmText(series.value) : 'No fixed rhythm · pick any free time'
);

// ─── Upload your set ────────────────────────────────────────────────────────

async function uploadFile(file: File | undefined) {
  if (!file) return;
  if (!/\.(mp3|wav)$/i.test(file.name)) {
    error.value = 'Upload an MP3 or WAV file';
    return;
  }
  error.value = null;
  uploaded.value = null;
  uploading.value = true;
  progress.value = 0;
  try {
    uploaded.value = await seriesApi.uploadSet(slug.value, file, (p) => (progress.value = p));
  } catch (e) {
    error.value = e instanceof Error ? e.message : 'The upload failed';
  } finally {
    uploading.value = false;
  }
}
function onPick(event: Event) {
  uploadFile((event.target as HTMLInputElement).files?.[0]);
}
function onDrop(event: DragEvent) {
  dragging.value = false;
  uploadFile(event.dataTransfer?.files?.[0]);
}

async function saveFile() {
  const target = replacing.value;
  if (!target || !uploaded.value || booking.value) return;
  booking.value = true;
  error.value = null;
  try {
    await seriesApi.replaceFile(target.id, uploaded.value.upload_id);
    await router.push(`/shows/${target.id}`);
  } catch (e) {
    error.value = e instanceof Error ? e.message : 'Could not save the file';
  } finally {
    booking.value = false;
  }
}

// ─── Book ───────────────────────────────────────────────────────────────────

async function book() {
  const len = length.value;
  if (!mode.value || !len) {
    asked.value = true;
    return;
  }
  if (!canBook.value) return;
  if (takeOver.value && !confirming.value) {
    confirming.value = true;
    return;
  }
  booking.value = true;
  error.value = null;
  try {
    // Now books the current minute; the server takes a start a few minutes back.
    const at = pickedNow.value ? berlinNow() : { date: date.value, minute: start.value };
    const episode = await seriesApi.book(slug.value, {
      date: at.date,
      start_time: hhmm(at.minute),
      end_time: hhmm(at.minute + len),
      mode: mode.value,
      ...(takeOver.value ? { take_over: true } : {}),
    });
    // Start show now opens the Soundcheck; a booked date asks to save it to the calendar.
    await router.push({
      path: `/shows/${episode.id}`,
      state: pickedNow.value ? { episodeSoundcheck: episode.id } : { episodeBooked: episode.id },
    });
  } catch (e) {
    // Usually another show took the time meanwhile: say why, mark it as taken.
    const reason = e instanceof Error ? e.message : 'Could not book the episode';
    await loadMonth(...monthOf(startDate.value), true).catch(() => undefined);
    error.value = reason;
  } finally {
    booking.value = false;
    confirming.value = false;
  }
}
</script>

<template>
  <div v-if="series" class="book-page">
    <router-link :to="`/shows/${series.slug}`" class="back-link"
      >&lt; {{ series.name }}</router-link
    >

    <header class="book-head">
      <div class="cover book-cover">
        <img
          v-if="series.cover_url"
          :src="series.cover_url"
          :srcset="series.cover_srcset ?? undefined"
          sizes="96px"
          :alt="`Cover of ${series.name}`"
        />
        <span v-else class="cover-initials" aria-hidden="true">{{ initials(series.name) }}</span>
      </div>
      <div class="head-text">
        <p class="pill eyebrow">{{ replacing ? 'Upload your set' : 'Book an episode' }}</p>
        <h1 class="page-title">{{ series.name }}</h1>
        <p v-if="replacing" class="rhythm">
          {{ episodeDay(replacing.date) }} · {{ replacing.start_time }}–{{ replacing.end_time }} ·
          Pre-recorded
        </p>
        <p v-else class="rhythm">{{ rhythmLine }}</p>
      </div>
    </header>

    <section
      v-if="replacing"
      data-tour="upload-set"
      class="board-card upload"
      aria-label="Upload your set"
    >
      <div
        class="drop-zone"
        :class="{ dragging }"
        role="button"
        tabindex="0"
        @click="fileInput?.click()"
        @keydown.enter.prevent="fileInput?.click()"
        @keydown.space.prevent="fileInput?.click()"
        @dragover.prevent="dragging = true"
        @dragleave="dragging = false"
        @drop.prevent="onDrop"
      >
        <span>Drop your set here · MP3 or WAV</span>
        <progress v-if="uploading" :value="progress" max="100"></progress>
      </div>
      <input
        ref="fileInput"
        type="file"
        accept=".mp3,.wav,audio/mpeg,audio/wav"
        class="file-input"
        @change="onPick"
      />
      <p v-if="uploaded" class="pill ok">
        {{ uploaded.filename }} · {{ setLength(uploaded.duration) }} · uploaded
      </p>
      <p v-if="error" class="status bad" role="alert">{{ error }}</p>
      <BaseButton
        class="save-button"
        :disabled="!uploaded || uploading"
        :loading="booking"
        @click="saveFile"
        >Save file</BaseButton
      >
    </section>

    <section v-else data-tour="when" class="board-card when" aria-labelledby="when-title">
      <div class="when-head">
        <h2 id="when-title" class="part-title">When</h2>
        <div class="switch" role="group" aria-label="View">
          <button
            type="button"
            :class="{ on: view === 'proposals' }"
            :aria-pressed="view === 'proposals'"
            @click="openView('proposals')"
          >
            Proposals
          </button>
          <button
            type="button"
            :class="{ on: view === 'calendar' }"
            :aria-pressed="view === 'calendar'"
            @click="openView('calendar')"
          >
            Calendar
          </button>
        </div>
      </div>

      <div v-if="view === 'proposals'" class="cards">
        <button
          type="button"
          class="slot now"
          :class="{ on: pickedNow }"
          :aria-label="`Now · ${hhmm(clock.minute)}`"
          :aria-pressed="pickedNow"
          @click="pickNow"
        >
          <b class="now-word">Now</b>
          <span class="now-time"
            ><span class="dot" aria-hidden="true"></span>{{ hhmm(clock.minute) }}</span
          >
          <span>Today</span>
          <span v-if="length" class="time">until {{ hhmm(clock.minute + length) }}</span>
          <span class="slot-tag">Live</span>
        </button>
        <span class="sep" aria-hidden="true"></span>
        <button
          v-for="c in cards"
          :key="c.key"
          type="button"
          class="slot"
          :class="{ on: c.on }"
          :aria-label="c.label"
          :aria-pressed="c.on"
          @click="pickProposal(c.p)"
        >
          <span>{{ c.weekday }}</span>
          <b class="num">{{ c.num }}</b>
          <span class="month">{{ c.month }}</span>
          <span class="time">{{ c.time }}</span>
          <span class="slot-tag">{{ c.p.tag }}</span>
        </button>
        <button type="button" class="slot more" @click="openView('calendar')">
          <svg width="22" height="22" viewBox="0 0 24 24" aria-hidden="true">
            <rect x="3" y="5" width="18" height="16" rx="2" />
            <path d="M3 10h18M8 3v4M16 3v4" />
          </svg>
          More days
        </button>
      </div>

      <div v-else class="calendar">
        <BookMonth
          class="month-grid"
          :picked="date"
          :today="today"
          :proposed="proposedDates"
          :busy="busyDates"
          @pick="pickDay"
          @month="onMonth"
        />
        <TimeSpinners stacked no-length :start="start" :length="length ?? 0" @change="setStart" />
        <section class="day-list" aria-labelledby="day-title">
          <h2 id="day-title" class="part-title">Shows on {{ episodeDay(date) }}</h2>
          <ul class="day-rows">
            <li
              v-for="r in dayRows.rows"
              :key="`${r.at} ${r.mine}`"
              :class="{ mine: r.mine, bad: r.bad }"
            >
              <span class="row-time">{{ r.time }}</span>
              <span class="row-name">{{ r.meta }}</span>
            </li>
          </ul>
          <p v-if="!dayRows.others" class="hint">No other shows on this day.</p>
        </section>
      </div>

      <div class="bottom-bar">
        <p v-if="problem || error" class="status bad" role="alert">{{ problem ?? error }}</p>
        <p
          v-else-if="todo"
          class="status"
          :class="{ bad: asked }"
          :role="asked ? 'alert' : undefined"
        >
          Pick {{ todo }}.
        </p>
        <p v-else class="status"></p>

        <div v-if="confirming && takeOver" class="take-over">
          <p class="take-over-question" role="alert">{{ takeOver }}</p>
          <div class="take-over-actions">
            <BaseButton variant="secondary" :disabled="booking" @click="confirming = false"
              >Cancel</BaseButton
            >
            <BaseButton :disabled="!canBook" :loading="booking" @click="book"
              >Book over it</BaseButton
            >
          </div>
        </div>
        <template v-else>
          <div
            class="length-box"
            :class="{ 'has-error': asked && !length }"
            role="group"
            aria-label="Length"
          >
            <span class="label">Length</span>
            <button
              type="button"
              aria-label="Shorter"
              :disabled="!length || length <= shortest"
              @click="stepLength(false)"
            >
              −
            </button>
            <output :class="{ empty: !length }" aria-live="polite">{{ lengthName }}</output>
            <button
              type="button"
              aria-label="Longer"
              :disabled="!!length && length >= longest"
              @click="stepLength(true)"
            >
              +
            </button>
          </div>
          <div
            data-tour="book-mode"
            class="modes"
            :class="{ 'has-error': asked && !mode }"
            role="radiogroup"
            aria-label="Mode"
          >
            <label class="mode" :class="{ on: mode === 'live' }">
              <input
                type="radio"
                name="book-mode"
                value="live"
                :checked="mode === 'live'"
                @change="chooseMode('live')"
              />
              <svg class="mode-icon" viewBox="0 0 24 24" aria-hidden="true">
                <circle cx="12" cy="12" r="2" />
                <path
                  d="M16.2 7.8a6 6 0 0 1 0 8.4M7.8 16.2a6 6 0 0 1 0-8.4M19.1 4.9a10 10 0 0 1 0 14.2M4.9 19.1a10 10 0 0 1 0-14.2"
                />
              </svg>
              Live
            </label>
            <label class="mode" :class="{ on: mode === 'prerecorded' }">
              <input
                type="radio"
                name="book-mode"
                value="prerecorded"
                :checked="mode === 'prerecorded'"
                @change="chooseMode('prerecorded')"
              />
              <svg class="mode-icon" viewBox="0 0 24 24" aria-hidden="true">
                <rect x="2" y="6" width="20" height="13" rx="2" />
                <circle cx="8" cy="12.5" r="2" />
                <circle cx="16" cy="12.5" r="2" />
                <path d="M8 14.5h8" />
              </svg>
              Pre-recorded
            </label>
          </div>
          <BaseButton
            data-tour="book-button"
            class="book-button"
            :aria-disabled="!canBook"
            :loading="booking"
            @click="book"
            >{{ bookText }}</BaseButton
          >
        </template>
      </div>
    </section>
  </div>
  <p v-else-if="error" class="status bad" role="alert">{{ error }}</p>
</template>

<style scoped>
.book-page {
  --live: #ff5a5a;
  --pick: #7ea2ff;
  display: flex;
  flex-direction: column;
  gap: var(--spacing-lg);
}

.back-link {
  font-size: var(--font-size-sm);
  color: var(--color-text-muted);
}

.book-head {
  display: flex;
  align-items: center;
  gap: var(--spacing-lg);
}

.book-cover {
  width: 96px;
  height: 96px;
  border-radius: var(--radius-lg);
  background: var(--color-surface-alt);
}

.book-cover img {
  width: 100%;
  height: 100%;
  object-fit: cover;
}

.cover-initials {
  display: flex;
  align-items: center;
  justify-content: center;
  width: 100%;
  height: 100%;
  color: var(--color-primary);
  font: 700 2rem/1 var(--font-family);
}

.head-text {
  display: flex;
  flex-direction: column;
  gap: var(--spacing-xs);
  min-width: 0;
}

.eyebrow {
  margin: 0;
  font-size: var(--font-size-xs);
  letter-spacing: 0.08em;
  text-transform: uppercase;
  color: var(--color-text-muted);
}

.page-title,
.rhythm {
  margin: 0;
}

.rhythm {
  color: var(--color-text-muted);
}

.when,
.upload {
  padding: var(--spacing-lg);
  display: flex;
  flex-direction: column;
  gap: var(--spacing-lg);
}

.part-title {
  margin: 0;
  font: 600 var(--font-size-xs) var(--font-ui);
  letter-spacing: 0.08em;
  text-transform: uppercase;
  color: var(--color-text-muted);
}

button {
  font-family: var(--font-ui);
}

button:disabled {
  cursor: not-allowed;
}

/* When + the view switch on its right. */
.when-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: var(--spacing-md);
}

.switch {
  display: inline-flex;
  gap: 4px;
  padding: 4px;
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
  background: var(--color-surface-alt);
}

.switch button {
  min-height: 40px;
  padding: 0 var(--spacing-md);
  border: 0;
  border-radius: var(--radius-sm);
  background: transparent;
  color: var(--color-text-muted);
  font-weight: 600;
  cursor: pointer;
}

.switch button.on {
  background: rgb(255 236 68 / 14%);
  color: var(--color-primary);
}

/* Proposals: one centred row that scrolls sideways on a phone. */
.cards {
  display: flex;
  justify-content: safe center;
  align-items: stretch;
  gap: var(--spacing-sm);
  overflow-x: auto;
  padding-bottom: var(--spacing-xs);
}

.slot {
  flex: 0 0 132px;
  min-height: 152px;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 2px;
  border: 1px solid var(--color-border);
  border-radius: var(--radius-lg);
  background: var(--color-surface-alt);
  color: var(--color-text);
  font-size: var(--font-size-xs);
  cursor: pointer;
}

.slot .num {
  font: 700 2rem/1.1 var(--font-family);
}

.slot .month {
  opacity: 0.7;
}

.slot .time {
  margin-top: var(--spacing-xs);
  font: 600 var(--font-size-sm) var(--font-family);
}

.slot .slot-tag {
  color: var(--color-text-muted);
}

.slot.on {
  border-color: var(--color-primary);
  background: rgb(255 236 68 / 10%);
  color: var(--color-primary);
}

.slot.on .slot-tag {
  color: inherit;
}

.slot.more {
  border-style: dashed;
  color: var(--color-text-muted);
  fill: none;
  stroke: currentColor;
  stroke-width: 2;
}

/* Now: soft red, set apart by a gap and a thin line. */
.slot.now {
  border-color: rgb(255 90 90 / 55%);
  background: rgb(255 90 90 / 8%);
  color: #ffc2c2;
}

.slot.now .slot-tag {
  color: var(--live);
  font-weight: 700;
}

.slot.now.on {
  border-color: var(--live);
  background: rgb(255 90 90 / 18%);
  box-shadow: inset 0 0 0 1px var(--live);
  color: #ffd6d6;
}

.now-word {
  font: 700 1.4rem/1.1 var(--font-family);
}

.now-time {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  font: 700 var(--font-size-md) var(--font-family);
}

.sep {
  flex: none;
  width: 1px;
  margin: 0 calc(18px - var(--spacing-sm));
  background: var(--color-border);
}

.dot {
  display: inline-block;
  width: 10px;
  height: 10px;
  border-radius: 50%;
  background: var(--live);
  animation: pulse 1.4s infinite;
}

@keyframes pulse {
  from {
    box-shadow: 0 0 0 0 rgb(255 90 90 / 60%);
  }
  to {
    box-shadow: 0 0 0 8px rgb(255 90 90 / 0%);
  }
}

@media (prefers-reduced-motion: reduce) {
  .dot {
    animation: none;
  }
}

/* Calendar: month grid, then the spinners, then a line and the day's shows. */
.calendar {
  display: flex;
  flex-wrap: wrap;
  align-items: flex-start;
  gap: var(--spacing-xl);
}

.month-grid {
  flex: 0 1 420px;
  min-width: 280px;
}

.day-list {
  flex: 1 1 220px;
  align-self: stretch;
  display: flex;
  flex-direction: column;
  gap: var(--spacing-sm);
  padding-left: var(--spacing-xl);
  border-left: 1px solid var(--color-border);
}

.day-rows {
  margin: 0;
  padding: 0;
  list-style: none;
  display: flex;
  flex-direction: column;
  gap: var(--spacing-sm);
}

.day-rows li {
  display: flex;
  flex-direction: column;
  gap: 2px;
  padding: var(--spacing-sm) var(--spacing-md);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
  background: var(--color-surface-alt);
}

.day-rows li.mine {
  border: 1px dashed var(--color-primary);
  background: rgb(255 236 68 / 6%);
}

.day-rows li.bad {
  border-color: #ff8a8a;
  background: rgb(255 90 90 / 8%);
  color: #ff8a8a;
}

.row-time {
  font: 700 var(--font-size-md) var(--font-family);
}

.row-name {
  font-size: var(--font-size-sm);
  color: var(--color-text-muted);
}

.day-rows li.bad .row-name {
  color: inherit;
}

.hint {
  margin: 0;
  font-size: var(--font-size-sm);
  color: var(--color-text-muted);
}

/* Bottom bar: status, Live and Pre-recorded, Book. */
.bottom-bar {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: var(--spacing-md);
  padding-top: var(--spacing-lg);
  border-top: 1px solid var(--color-border);
}

.status {
  flex: 1 1 140px;
  margin: 0;
  font-size: var(--font-size-sm);
  color: var(--color-text-muted);
}

.status.bad {
  color: var(--color-error);
}

.modes {
  display: flex;
  gap: var(--spacing-sm);
}

.mode {
  position: relative;
  display: inline-flex;
  align-items: center;
  gap: var(--spacing-sm);
  height: 52px;
  padding: 0 var(--spacing-md);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
  background: var(--color-surface-alt);
  color: var(--color-text);
  font: 600 var(--font-size-md) var(--font-ui);
  cursor: pointer;
}

.mode input {
  position: absolute;
  inset: 0;
  margin: 0;
  opacity: 0;
  cursor: pointer;
}

.mode:has(input:focus-visible) {
  outline: 2px solid var(--color-primary);
  outline-offset: 2px;
}

.mode-icon {
  flex: none;
  width: 22px;
  height: 22px;
  fill: none;
  stroke: currentColor;
  stroke-width: 2;
  stroke-linecap: round;
}

.modes.has-error .mode {
  border-color: var(--color-error);
}

/* Length: as high as Live, − the length + inside. */
.length-box {
  display: inline-flex;
  align-items: center;
  gap: var(--spacing-xs);
  height: 52px;
  padding: 0 4px 0 var(--spacing-md);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
  background: var(--color-surface-alt);
}

.length-box.has-error {
  border-color: var(--color-error);
}

.length-box .label {
  margin-right: var(--spacing-xs);
  font-size: var(--font-size-sm);
  color: var(--color-text-muted);
}

.length-box output {
  min-width: 6ch;
  text-align: center;
  font: 600 var(--font-size-md) var(--font-ui);
}

.length-box output.empty {
  color: var(--color-text-muted);
  font-weight: 400;
}

.length-box button {
  width: 36px;
  height: 40px;
  border: 0;
  border-radius: var(--radius-sm);
  background: transparent;
  color: var(--color-text);
  font: 700 20px var(--font-ui);
  cursor: pointer;
}

.length-box button:hover:not(:disabled) {
  background: rgb(255 255 255 / 8%);
  color: var(--color-primary);
}

.length-box button:disabled {
  opacity: 0.35;
  cursor: default;
}

.mode.on {
  border-color: var(--pick);
  background: rgb(126 162 255 / 14%);
  box-shadow: inset 0 0 0 1px var(--pick);
  color: #d6e1ff;
}

.mode.on .mode-icon {
  color: var(--pick);
}

.book-button {
  min-height: 52px;
}

.take-over {
  flex: 1 1 360px;
  display: grid;
  gap: var(--spacing-sm);
}

.take-over-question {
  margin: 0;
  font-size: var(--font-size-sm);
}

.take-over-actions {
  display: flex;
  gap: var(--spacing-sm);
}

.take-over-actions > * {
  flex: 1;
}

/* Upload your set. */
.drop-zone {
  border: 1.5px dashed var(--pick);
  border-radius: var(--radius-lg);
  background: rgb(126 162 255 / 5%);
  padding: var(--spacing-xl) var(--spacing-lg);
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: var(--spacing-sm);
  cursor: pointer;
  color: var(--color-text-muted);
  text-align: center;
}

.drop-zone.dragging {
  background: rgb(126 162 255 / 14%);
}

.file-input {
  display: none;
}

.pill.ok {
  margin: 0;
  color: var(--color-success);
}

.save-button {
  align-self: flex-end;
  min-height: 52px;
}

@media (max-width: 640px) {
  .cards {
    justify-content: flex-start;
  }

  .day-list {
    padding-left: 0;
    border-left: 0;
  }

  .modes,
  .book-button {
    flex: 1 1 100%;
  }

  .mode {
    flex: 1;
    justify-content: center;
  }
}
</style>

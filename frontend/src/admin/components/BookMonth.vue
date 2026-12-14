<script setup lang="ts">
import { computed, nextTick, ref, useId, watch } from 'vue';
import { addDays } from '../bookSlot';

// Month grid of Book Slot's Calendar (flow `book-calendar`, rev 60): Monday
// first, the picked day yellow, proposed days blue with a dot, today ringed,
// a grey dot on days with another show. A date grid as in the APG date
// picker: one day is in the tab order, arrow keys move, Enter or Space picks.
// Days before today cannot be picked.

const props = defineProps<{
  picked: string | null;
  today: string;
  proposed: readonly string[];
  busy: readonly string[];
}>();
const emit = defineEmits<{
  pick: [date: string];
  /** The shown month changed: its first and last day, so the page can load its booked times. */
  month: [first: string, last: string];
}>();

const monthOf = (date: string) => `${date.slice(0, 7)}-01`;
function shiftMonth(month: string, by: number): string {
  const [y, m] = month.split('-').map(Number);
  const at = new Date(Date.UTC(y, m - 1 + by, 1));
  return at.toISOString().slice(0, 10);
}
const daysIn = (month: string) => {
  const [y, m] = month.split('-').map(Number);
  return new Date(Date.UTC(y, m, 0)).getUTCDate();
};
const weekday = (date: string) => (new Date(`${date}T12:00:00Z`).getUTCDay() + 6) % 7;
const longDay = (date: string) =>
  new Date(`${date}T12:00:00Z`).toLocaleDateString('en-GB', {
    weekday: 'long',
    day: 'numeric',
    month: 'long',
    timeZone: 'UTC',
  });

const shown = ref(monthOf(props.picked ?? props.today));
/** The one day in the tab order. */
const focusDate = ref(props.picked ?? props.today);
watch(
  () => props.picked,
  (d) => {
    if (!d) return;
    shown.value = monthOf(d);
    focusDate.value = d;
  }
);

const firstMonth = computed(() => monthOf(props.today));
const title = computed(() =>
  new Date(`${shown.value}T12:00:00Z`).toLocaleDateString('en-GB', {
    month: 'long',
    year: 'numeric',
    timeZone: 'UTC',
  })
);
const titleId = useId();
watch(shown, (m) => emit('month', m, `${m.slice(0, 8)}${String(daysIn(m)).padStart(2, '0')}`), {
  immediate: true,
});

/** The tab stop of the shown month: the focused day when it is there, else the first open day. */
const tabStop = computed(() => {
  if (monthOf(focusDate.value) === shown.value && focusDate.value >= props.today) {
    return focusDate.value;
  }
  return shown.value === firstMonth.value ? props.today : shown.value;
});

const weeks = computed(() => {
  const lead = weekday(shown.value);
  const count = Math.ceil((lead + daysIn(shown.value)) / 7) * 7;
  const cells = Array.from({ length: count }, (_, k) => {
    const n = k - lead + 1;
    if (n < 1 || n > daysIn(shown.value)) return null;
    const date = `${shown.value.slice(0, 8)}${String(n).padStart(2, '0')}`;
    const past = date < props.today;
    const proposed = props.proposed.includes(date);
    const busy = props.busy.includes(date);
    return {
      date,
      n,
      past,
      proposed,
      busy,
      picked: date === props.picked,
      today: date === props.today,
      label: [
        longDay(date),
        date === props.today ? 'today' : '',
        proposed ? 'proposed' : '',
        busy ? 'another show booked' : '',
      ]
        .filter(Boolean)
        .join(', '),
    };
  });
  return Array.from({ length: count / 7 }, (_, w) => cells.slice(w * 7, w * 7 + 7));
});

const grid = ref<HTMLElement | null>(null);
async function moveTo(date: string) {
  const to = date < props.today ? props.today : date;
  focusDate.value = to;
  shown.value = monthOf(to);
  await nextTick();
  grid.value?.querySelector<HTMLElement>(`[data-date="${to}"]`)?.focus();
}

function pick(date: string) {
  if (date < props.today) return;
  focusDate.value = date;
  emit('pick', date);
}

function onKey(event: KeyboardEvent, date: string) {
  const moves: Record<string, () => string> = {
    ArrowLeft: () => addDays(date, -1),
    ArrowRight: () => addDays(date, 1),
    ArrowUp: () => addDays(date, -7),
    ArrowDown: () => addDays(date, 7),
    Home: () => addDays(date, -weekday(date)),
    End: () => addDays(date, 6 - weekday(date)),
    PageUp: () => sameDay(date, -1),
    PageDown: () => sameDay(date, 1),
  };
  if (event.key === 'Enter' || event.key === ' ') {
    event.preventDefault();
    pick(date);
  } else if (moves[event.key]) {
    event.preventDefault();
    void moveTo(moves[event.key]());
  }
}

/** The same day number one month on or back, or that month's last day. */
function sameDay(date: string, by: number): string {
  const month = shiftMonth(monthOf(date), by);
  const n = Math.min(Number(date.slice(8)), daysIn(month));
  return `${month.slice(0, 8)}${String(n).padStart(2, '0')}`;
}

function flip(by: number) {
  shown.value = shiftMonth(shown.value, by);
}

const HEAD = ['Mo', 'Di', 'Mi', 'Do', 'Fr', 'Sa', 'So'];
</script>

<template>
  <div class="month">
    <div class="month-nav">
      <button
        type="button"
        class="nav"
        aria-label="Previous month"
        :disabled="shown <= firstMonth"
        @click="flip(-1)"
      >
        <svg viewBox="0 0 24 24" aria-hidden="true"><path d="m15 6-6 6 6 6" /></svg>
      </button>
      <span :id="titleId" class="month-title" aria-live="polite">{{ title }}</span>
      <button type="button" class="nav" aria-label="Next month" @click="flip(1)">
        <svg viewBox="0 0 24 24" aria-hidden="true"><path d="m9 6 6 6-6 6" /></svg>
      </button>
    </div>
    <table ref="grid" class="grid" role="grid" :aria-labelledby="titleId">
      <thead>
        <tr>
          <th v-for="h in HEAD" :key="h" scope="col">{{ h }}</th>
        </tr>
      </thead>
      <tbody>
        <tr v-for="(week, w) in weeks" :key="w">
          <td
            v-for="(c, i) in week"
            :key="c?.date ?? `e${w}-${i}`"
            :role="c ? 'gridcell' : undefined"
            :class="
              c
                ? {
                    cd: true,
                    past: c.past,
                    sug: c.proposed && !c.picked,
                    on: c.picked,
                    today: c.today,
                  }
                : 'empty'
            "
            :data-date="c?.date"
            :tabindex="c ? (c.date === tabStop ? 0 : -1) : undefined"
            :aria-label="c?.label"
            :aria-selected="c ? c.picked : undefined"
            :aria-current="c?.today ? 'date' : undefined"
            :aria-disabled="c?.past ? 'true' : undefined"
            @click="c && pick(c.date)"
            @keydown="c && onKey($event, c.date)"
          >
            <template v-if="c">
              <span aria-hidden="true">{{ c.n }}</span>
              <span v-if="c.busy" class="bdot" aria-hidden="true"></span>
              <span v-if="c.proposed" class="pdot" aria-hidden="true"></span>
            </template>
          </td>
        </tr>
      </tbody>
    </table>
    <div class="legend" aria-hidden="true">
      <span><i class="sw picked"></i>Picked</span>
      <span><i class="sw proposed"></i>Proposed</span>
      <span><i class="dot"></i>Another show booked</span>
      <span><i class="sw ring"></i>Today</span>
    </div>
  </div>
</template>

<style scoped>
.month {
  display: flex;
  flex-direction: column;
  gap: var(--spacing-sm);
}

.month-nav {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: var(--spacing-sm);
}

.month-title {
  font: 700 var(--font-size-lg) var(--font-family);
}

.nav {
  display: flex;
  align-items: center;
  justify-content: center;
  width: 44px;
  height: 44px;
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
  background: var(--color-surface-alt);
  color: var(--color-text);
  cursor: pointer;
}

.nav:disabled {
  opacity: 0.3;
  cursor: not-allowed;
}

.nav svg {
  width: 18px;
  height: 18px;
  fill: none;
  stroke: currentColor;
  stroke-width: 2.4;
  stroke-linecap: round;
  stroke-linejoin: round;
}

.grid {
  table-layout: fixed;
  border-collapse: separate;
  border-spacing: 6px;
  margin: -6px;
  width: calc(100% + 12px);
}

th {
  padding: 2px 0;
  font: 600 var(--font-size-xs) var(--font-ui);
  letter-spacing: 0.06em;
  color: var(--color-text-muted);
}

.cd {
  position: relative;
  height: 46px;
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
  background: var(--color-surface-alt);
  color: var(--color-text);
  font: 700 1rem var(--font-family);
  text-align: center;
  cursor: pointer;
  outline: none;
}

.cd:hover:not(.past) {
  border-color: var(--color-border-light);
}

.cd:focus-visible {
  box-shadow: 0 0 0 2px var(--color-primary);
}

.cd.past {
  opacity: 0.3;
  cursor: not-allowed;
}

.cd.sug {
  border-color: #7ea2ff;
  background: rgb(126 162 255 / 16%);
  color: #b4c8ff;
}

.cd.today {
  box-shadow: inset 0 0 0 2px var(--color-text);
}

.cd.on {
  border-color: var(--color-primary);
  background: var(--color-primary);
  color: #000;
}

.cd.on.today {
  box-shadow: inset 0 0 0 2px #000;
}

.bdot,
.pdot {
  position: absolute;
  width: 6px;
  height: 6px;
  border-radius: 50%;
}

.bdot {
  top: 5px;
  right: 5px;
  background: var(--color-text-muted);
}

.pdot {
  bottom: 4px;
  left: 50%;
  margin-left: -3px;
  background: #7ea2ff;
}

.cd.on .bdot,
.cd.on .pdot {
  background: #000;
}

.legend {
  display: flex;
  flex-wrap: wrap;
  gap: var(--spacing-xs) var(--spacing-md);
  font-size: var(--font-size-xs);
  color: var(--color-text-muted);
}

.legend span {
  display: inline-flex;
  align-items: center;
  gap: 6px;
}

.sw {
  display: inline-block;
  width: 14px;
  height: 14px;
  border-radius: 4px;
  box-sizing: border-box;
}

.sw.picked {
  background: var(--color-primary);
}

.sw.proposed {
  border: 1px solid #7ea2ff;
  background: rgb(126 162 255 / 16%);
}

.sw.ring {
  box-shadow: inset 0 0 0 2px var(--color-text);
}

.dot {
  display: inline-block;
  width: 6px;
  height: 6px;
  border-radius: 50%;
  background: var(--color-text-muted);
}
</style>

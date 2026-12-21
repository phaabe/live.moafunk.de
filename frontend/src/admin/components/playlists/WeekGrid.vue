<script setup lang="ts" generic="T extends { from: number; to: number }">
// The week of Schedule and of a playlist's When it plays: seven day columns
// with 24 hours, a line per hour and a yellow line at now. On phones a row of
// day buttons and the picked day as a list. The page draws the items:
// `default` places one in its day column (with `style`), `line` is its row in
// the phone list, `col` adds to a day column (the Timetable's hour mark).

const props = withDefaults(
  defineProps<{
    days: { name: string; date: string; items: T[] }[];
    /** 0 = Monday; -1 = another week. */
    today: number;
    /** Minutes of the day now. */
    now: number;
    /** The day the phone list shows. */
    day: number;
    itemKey: (item: T) => string;
    /** Pixels per hour; Schedule makes it smaller so the week fits the window. */
    hour?: number;
  }>(),
  { hour: 28 }
);
defineEmits<{ day: [i: number] }>();

const place = (item: T) => ({
  top: `${(item.from / 60) * props.hour + 1}px`,
  height: `${((item.to - item.from) / 60) * props.hour - 2}px`,
});
</script>

<template>
  <!-- Desktop: the week as a grid. -->
  <div class="grid">
    <span></span>
    <span v-for="(d, i) in days" :key="d.name" :class="['day-head', { today: i === today }]"
      ><b>{{ d.name }}</b> {{ d.date }}</span
    >
    <div class="hours" aria-hidden="true">
      <span v-for="h in 11" :key="h" :style="{ top: `${h * 2 * hour - 9}px` }">{{
        String(h * 2).padStart(2, '0')
      }}</span>
    </div>
    <div
      v-for="(d, i) in days"
      :key="`c${d.name}`"
      class="day-col"
      :style="{ height: `${24 * hour}px`, '--hour': `${hour}px` }"
    >
      <template v-for="item in d.items" :key="itemKey(item)">
        <slot :item="item" :day="i" :style="place(item)" />
      </template>
      <slot name="col" :day="i" />
      <span
        v-if="i === today"
        class="now-line"
        :style="{ top: `${(now / 60) * hour}px` }"
        aria-hidden="true"
      ></span>
    </div>
  </div>

  <!-- Phones: one day as a list. -->
  <div class="one-day">
    <div class="chips" role="group" aria-label="Day">
      <button
        v-for="(d, i) in days"
        :key="d.name"
        type="button"
        :class="['chip', { on: i === day }]"
        :aria-pressed="i === day"
        :aria-label="`${d.name} ${d.date}`"
        @click="$emit('day', i)"
      >
        {{ d.name }}<small>{{ d.date.slice(0, 2) }}</small>
      </button>
    </div>
    <template v-for="item in days[day].items" :key="itemKey(item)">
      <slot name="line" :item="item" :day="day" />
    </template>
  </div>
</template>

<style scoped>
.grid {
  display: grid;
  grid-template-columns: 40px repeat(7, minmax(0, 1fr));
}

.day-head {
  padding: 10px 4px;
  border-bottom: 1px solid #2a2a42;
  border-left: 1px solid #1e1e34;
  color: #c8c8d4;
  font: 13px var(--font-family);
  text-align: center;
}

.grid > span:first-child {
  border-bottom: 1px solid #2a2a42;
}

.day-head.today {
  color: var(--color-primary);
}

.hours,
.day-col {
  position: relative;
}

.hours span {
  position: absolute;
  right: 8px;
  color: #a0a0b4;
  font: 700 12px/18px var(--font-family);
}

.day-col {
  border-left: 1px solid #1e1e34;
  /* A line per hour, brighter at the hours with a label. None at 24:00: the card has its own. */
  background: repeating-linear-gradient(
      transparent 0 calc(var(--hour) - 1px),
      #1e1e34 0 var(--hour),
      transparent 0 calc(2 * var(--hour) - 1px),
      #2a2a42 0 calc(2 * var(--hour))
    )
    0 0 / 100% calc(100% - 1px) no-repeat;
}

.now-line {
  position: absolute;
  right: 0;
  left: 0;
  height: 2px;
  background: var(--color-primary);
  /* The rim keeps it visible on bright blocks. */
  box-shadow: 0 0 0 2px #0f0f23;
  pointer-events: none;
}

.one-day {
  display: none;
  flex-direction: column;
  gap: 12px;
  padding: 12px 16px 16px;
}

.chips {
  display: grid;
  grid-template-columns: repeat(7, minmax(0, 1fr));
  gap: 5px;
}

.chip {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 2px;
  min-width: 0;
  min-height: 52px;
  padding: 0;
  border: 1px solid #34344c;
  border-radius: var(--radius-lg);
  background: #06060f;
  color: #c8c8d4;
  font: 700 14px var(--font-ui);
  cursor: pointer;
}

.chip.on {
  border-color: var(--color-primary);
  background: rgba(255, 236, 68, 0.1);
  color: var(--color-primary);
}

.chip small {
  font: 700 11px var(--font-family);
}

@media (max-width: 760px) {
  .grid {
    display: none;
  }

  .one-day {
    display: flex;
  }
}
</style>

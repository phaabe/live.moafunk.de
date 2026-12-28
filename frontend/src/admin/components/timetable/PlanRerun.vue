<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { BaseButton } from '@shared/components';
import { rerunsApi, type RerunCandidate, type RerunFit } from '../../api';
import { episodeDay } from '../../episodeRow';
import { clock, minutes } from '../playlists/weekPlan';
import { hoursText, spanText, type PlanHour } from './plan';

// Flow screen `schedule-rerun` (rev 131, draft R2): the episodes of this
// person that can get one more rerun at this hour (Adds a replay). Moving a
// planned rerun is done on the episode page, so the card shows no Moves a
// planned rerun and no Not possible. A rerun is as long as its episode; a
// premiere after the hour cuts it, and the row says so in amber. Replay here
// saves at once.
const props = defineProps<{
  hour: PlanHour;
  readOnly: string | null;
}>();
const emit = defineEmits<{
  cancel: [];
  length: [minutes: number];
  saved: [];
}>();

const episodes = ref<RerunCandidate[] | null>(null);
const loadError = ref<string | null>(null);
/** The last ask: an answer for an hour the mark has left is dropped. */
let asked = 0;
async function load() {
  const n = ++asked;
  try {
    const list = (await rerunsApi.candidates(props.hour.date, clock(props.hour.from))).episodes;
    if (n !== asked) return;
    episodes.value = list;
    loadError.value = null;
  } catch (e) {
    console.error('Failed to load the episodes:', e);
    if (n === asked) loadError.value = 'Could not load the episodes.';
  }
}
// A drag in the week moves the hour: the list is for the new one.
watch(() => `${props.hour.date} ${props.hour.from}`, load, { immediate: true });

/** Episodes that can get a new rerun here. */
const addable = computed(() =>
  (episodes.value ?? []).filter((e) => !e.after && e.can_add && e.fit)
);
const query = ref('');
const show = ref<string | null>(null);
/** One chip per Show, in list order. */
const names = computed(() => [...new Set(addable.value.map((e) => e.name))]);
const shown = computed(() => {
  const q = query.value.trim().toLowerCase();
  return addable.value.filter(
    (e) =>
      (!show.value || e.name === show.value) &&
      (!q || `${e.name} ${e.title}`.toLowerCase().includes(q))
  );
});

interface Row {
  key: string;
  episode: RerunCandidate;
  text: string;
  meta: string;
  fit: RerunFit;
}
/** No line break inside: "· 3" and "h" on two lines read badly. */
const nobreak = (s: string) => s.replace(/ /g, '\u00a0');
const what = (e: RerunCandidate) =>
  `${e.title} · ${nobreak(episodeDay(e.date) + ' · ' + hoursText(e.minutes))}`;
const cutText = (e: RerunCandidate, fit: RerunFit) =>
  fit.cut ? ` Needs ${hoursText(e.minutes)}; it gets cut at ${fit.end_time}.` : '';
const rows = computed<Row[]>(() =>
  shown.value.map((e) => {
    const number = e.reruns.filter((r) => r.state !== 'missed').length + 1;
    return {
      key: String(e.show_id),
      episode: e,
      text: what(e),
      meta: `Becomes replay ${number}.${cutText(e, e.fit!)}`,
      fit: e.fit!,
    };
  })
);

const pickedKey = ref<string | null>(null);
const picked = computed(() => rows.value.find((r) => r.key === pickedKey.value) ?? null);
/** How long it plays here: to its cut, else its episode's length. */
const length = computed(() => {
  const r = picked.value;
  if (!r) return 60;
  return r.fit.cut
    ? (minutes(r.fit.end_time) - props.hour.from + 1440) % 1440 || 1440
    : r.episode.minutes;
});
watch(length, (l) => emit('length', l), { immediate: true });

const saving = ref(false);
const error = ref<string | null>(null);
async function save() {
  const r = picked.value;
  if (!r || saving.value) return;
  saving.value = true;
  error.value = null;
  const time = { date: props.hour.date, start_time: clock(props.hour.from), cut: r.fit.cut };
  try {
    await rerunsApi.add(r.episode.show_id, time);
    emit('saved');
  } catch (e) {
    error.value = e instanceof Error ? e.message : 'Could not set the replay';
  } finally {
    saving.value = false;
  }
}
</script>

<template>
  <div :class="['plan-form', { ro: readOnly }]">
    <label class="pl-field find"
      ><span class="label">Find an episode</span
      ><input v-model="query" type="search" placeholder="Show name or episode number"
    /></label>
    <div v-if="names.length > 1" class="chips" role="group" aria-label="Show">
      <button type="button" :aria-pressed="!show" @click="show = null">All</button>
      <button
        v-for="n in names"
        :key="n"
        type="button"
        :aria-pressed="show === n"
        @click="show = n"
      >
        {{ n }}
      </button>
    </div>
    <div class="list">
      <p v-if="loadError" class="field-error" role="alert">{{ loadError }}</p>
      <p v-else-if="episodes && !addable.length" class="pl-text">
        No episode of yours can be played again here.
      </p>
      <template v-if="rows.length">
        <h2 class="pl-label">Adds a replay</h2>
        <ul class="rows">
          <li v-for="r in rows" :key="r.key">
            <button
              type="button"
              class="row"
              :aria-pressed="pickedKey === r.key"
              :disabled="!!readOnly"
              @click="pickedKey = r.key"
            >
              <img
                v-if="r.episode.cover_srcset"
                class="thumb"
                :srcset="r.episode.cover_srcset"
                sizes="40px"
                alt=""
                loading="lazy"
              /><span v-else class="thumb" aria-hidden="true"></span
              ><span class="row-text"
                ><b>{{ r.text }}</b
                >{{ ' ' }}<small :class="{ cut: r.fit.cut }">{{ r.meta }}</small></span
              >
            </button>
          </li>
        </ul>
      </template>
    </div>
    <div class="bar">
      <p v-if="readOnly" class="pl-text">{{ readOnly }}</p>
      <p v-else-if="error" class="field-error" role="alert">{{ error }}</p>
      <div class="pl-actions">
        <BaseButton variant="secondary" @click="emit('cancel')">Cancel</BaseButton>
        <BaseButton v-if="!readOnly" :disabled="!picked" :loading="saving" @click="save"
          >Replay here · {{ spanText(hour.from, length) }}</BaseButton
        >
      </div>
    </div>
  </div>
</template>

<style scoped src="./planForm.css"></style>

<style scoped>
.find input[type='search'] {
  font-size: 15px;
}

.chips {
  display: flex;
  flex: none;
  gap: 6px;
  overflow-x: auto;
  scrollbar-width: none;
}

.chips button {
  flex: none;
  min-height: 34px;
  padding: 0 12px;
  border: 1px solid #34344c;
  border-radius: 999px;
  background: none;
  color: #e4e4ee;
  font: 700 13px var(--font-ui);
  cursor: pointer;
}

.chips button[aria-pressed='true'] {
  border-color: var(--color-primary);
  color: var(--color-primary);
}

.list {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.rows {
  display: flex;
  flex-direction: column;
  gap: 6px;
  margin: 0 0 6px;
  padding: 0;
  list-style: none;
}

.row {
  display: flex;
  align-items: flex-start;
  gap: 10px;
  width: 100%;
  padding: 8px;
  border: 1px solid #2a2a42;
  border-radius: 10px;
  background: #141430;
  color: #eee;
  font-family: var(--font-ui);
  text-align: left;
  cursor: pointer;
}

.row[aria-pressed='true'] {
  border-color: var(--color-show);
  box-shadow: inset 3px 0 0 var(--color-show);
}

.row:disabled {
  cursor: default;
}

.thumb {
  flex: none;
  width: 40px;
  height: 40px;
  border-radius: 6px;
  object-fit: cover;
  background: #2a2a42;
}

.row-text {
  display: flex;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
}

.row-text b {
  font-size: 14px;
}

.row-text small {
  color: #c8c8d4;
  font-size: 12px;
}

.row-text small.cut {
  color: #fbbf24;
}
</style>

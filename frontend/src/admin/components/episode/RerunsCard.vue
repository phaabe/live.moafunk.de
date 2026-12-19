<script setup lang="ts">
import { computed, ref } from 'vue';
import { BaseButton } from '@shared/components';
import { rerunsApi, type EpisodeReruns, type Rerun, type RerunFree } from '../../api';
import { episodeDay } from '../../episodeRow';
import { kindText, STATE_LABEL } from '../../reruns';
import BoardIcon from '../BoardIcon.vue';
import EpisodeCard from './EpisodeCard.vue';

// Flow screen `episode-reruns` (rev 124): when the app plays the episode
// again. Each rerun is a row: its date and time in a dashed block, then
// "Rerun 1 · Planned · Day rerun time · planned by the app". A planned rerun
// has Change (a box under the row: 4 free rerun times, or another date and
// start) and Remove. With fewer than 2 planned or aired, Add a rerun.

const props = defineProps<{ showId: number; data: EpisodeReruns }>();
const emit = defineEmits<{ changed: [data: EpisodeReruns] }>();

const busy = ref(false);
const error = ref<string | null>(null);
/** The rerun whose Change box is open. */
const changing = ref<number | null>(null);
const tile = ref<RerunFree | null>(null);
const other = ref({ date: '', start_time: '' });

const editable = (r: Rerun) => props.data.can_edit && r.state === 'planned';
const info = (r: Rerun) =>
  [
    `Rerun ${r.number}`,
    STATE_LABEL[r.state],
    `${kindText(r.kind)} rerun time`,
    r.set_by_host ? 'set by a host' : 'planned by the app',
  ].join(' · ');
const free = (f: RerunFree) => `${episodeDay(f.date)} · ${f.start_time}`;

function openChange(r: Rerun) {
  changing.value = changing.value === r.id ? null : r.id;
  tile.value = null;
  other.value = { date: '', start_time: '' };
  error.value = null;
}
/** A tile, else the typed date and start. */
const time = computed(() =>
  tile.value
    ? { date: tile.value.date, start_time: tile.value.start_time }
    : other.value.date && other.value.start_time
      ? other.value
      : null
);

async function run(call: () => Promise<EpisodeReruns>) {
  busy.value = true;
  error.value = null;
  try {
    emit('changed', await call());
    changing.value = null;
  } catch (e) {
    error.value = e instanceof Error ? e.message : 'That did not work.';
  } finally {
    busy.value = false;
  }
}
const save = (r: Rerun) =>
  time.value && run(() => rerunsApi.change(props.showId, r.id, time.value!));
const remove = (r: Rerun) => run(() => rerunsApi.remove(props.showId, r.id));
const add = () => run(() => rerunsApi.add(props.showId));
</script>

<template>
  <EpisodeCard title="Reruns" state="next" class="reruns">
    <template #icon><BoardIcon name="repeat" /></template>
    <p class="ep-lead">
      The app plays this episode again at these times. It plays the file the Recording tab shows
      then.
    </p>
    <p v-if="!data.reruns.length" class="empty">None planned.</p>
    <ul v-else class="rows">
      <li v-for="r in data.reruns" :key="r.id" :class="['rerun', r.state]">
        <div class="when">
          <b>{{ episodeDay(r.date) }}</b
          ><span class="sep"> · </span><small>{{ r.start_time }}–{{ r.end_time }}</small>
        </div>
        <div class="what">{{ info(r) }}</div>
        <div v-if="editable(r)" class="actions">
          <BaseButton variant="secondary" :disabled="busy" @click="openChange(r)"
            ><BoardIcon name="pencil" :size="16" />Change</BaseButton
          >
          <BaseButton variant="secondary" :disabled="busy" @click="remove(r)"
            ><BoardIcon name="close" :size="16" />Remove</BaseButton
          >
        </div>
        <form v-if="changing === r.id" class="change" @submit.prevent="save(r)">
          <p class="change-title">New time for rerun {{ r.number }}</p>
          <div v-if="data.free.length" class="tiles" role="group" aria-label="Free rerun times">
            <button
              v-for="f in data.free"
              :key="f.starts_at"
              type="button"
              :class="['tile', { on: tile?.starts_at === f.starts_at }]"
              :aria-pressed="tile?.starts_at === f.starts_at"
              @click="tile = tile?.starts_at === f.starts_at ? null : f"
            >
              <b>{{ free(f) }}</b
              ><small>{{ f.kind }} rerun time</small>
            </button>
          </div>
          <p class="change-title">Or another time</p>
          <div class="other">
            <label class="pl-field"
              ><span class="label">Date</span
              ><input v-model="other.date" type="date" class="input" @input="tile = null"
            /></label>
            <label class="pl-field"
              ><span class="label">Start</span
              ><input
                v-model="other.start_time"
                type="time"
                step="900"
                class="input"
                @input="tile = null"
            /></label>
          </div>
          <div class="change-actions">
            <BaseButton variant="secondary" @click="changing = null">Cancel</BaseButton>
            <BaseButton type="submit" :disabled="busy || !time">Save</BaseButton>
          </div>
        </form>
      </li>
    </ul>
    <p v-if="error" class="field-error" role="alert">{{ error }}</p>
    <BaseButton v-if="data.can_add" variant="secondary" :disabled="busy" class="add" @click="add"
      ><BoardIcon name="plus" :size="16" />Add a rerun</BaseButton
    >
  </EpisodeCard>
</template>

<style scoped>
.rows {
  display: flex;
  flex-direction: column;
  gap: 10px;
  margin: 0;
  padding: 0;
  list-style: none;
}

.rerun {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 12px 16px;
  padding: 10px;
  border: 1px solid #2a2a42;
  border-radius: var(--radius-lg);
}

/* The date and time in a dashed block, as reruns on the Schedule. */
.when {
  display: flex;
  flex: none;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 4px;
  width: 112px;
  min-height: 56px;
  border: 1px dashed #7ea2ff;
  border-radius: var(--radius-md);
  color: #fff;
  font-family: var(--font-family);
}

.when b {
  font-size: 15px;
}

.when small {
  font-size: 12px;
  font-weight: 700;
}

.what {
  flex: 1 1 200px;
  color: #d0d0dc;
}

.rerun.missed .what {
  color: var(--color-warning);
}

.rerun.removed .what,
.rerun.aired .what {
  color: #8e8ea4;
}

.actions {
  display: flex;
  gap: 10px;
}

.change {
  display: flex;
  flex-direction: column;
  gap: 10px;
  width: 100%;
  padding-top: 10px;
  border-top: 1px solid #2a2a42;
}

.change-title {
  margin: 0;
  color: #fff;
  font-weight: 700;
}

.tiles {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(150px, 1fr));
  gap: 8px;
}

.tile {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 2px;
  padding: 10px 12px;
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
  background: var(--color-surface-alt);
  color: var(--color-text);
  font: inherit;
  text-align: left;
  cursor: pointer;
}

.tile small {
  color: #a8a8bc;
}

.tile.on {
  border: 2px solid var(--color-primary);
  background: rgb(255 236 68 / 10%);
  color: var(--color-primary);
}

.other {
  display: flex;
  flex-wrap: wrap;
  gap: 10px;
}

.change-actions {
  display: flex;
  justify-content: flex-end;
  gap: 10px;
}

.add {
  align-self: flex-start;
}
</style>

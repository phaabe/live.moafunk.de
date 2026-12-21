<script setup lang="ts">
import { computed, onUnmounted, ref } from 'vue';
import { BaseButton } from '@shared/components';
import { playlistsApi, type JingleSet, type Playlist, type TrackItem } from '../../api';
import { setLength } from '../../episodeRow';
import BoardIcon from '../BoardIcon.vue';
import ConfirmDialog from './ConfirmDialog.vue';
import ListenButton from './ListenButton.vue';
import OnOffSwitch from './OnOffSwitch.vue';
import StepButtons from './StepButtons.vue';
import { stopListening } from './listen';
import { listText } from './variants';

// Flow screen `playlist-jingles` (rev 136): the third tab of a playlist. How
// jingles play here, and the one list of jingles of all playlists as a table:
// a tick per jingle says if it plays here. Every change acts at once.
const props = defineProps<{
  playlist: Playlist;
  playlists: Playlist[];
  canChange: boolean;
  /** Runs a change and loads the playlists again. */
  change: (run: () => Promise<unknown>) => Promise<boolean>;
}>();

const AUDIO = '.mp3,.wav,.flac,.aac,.m4a,.ogg,.aif,.aiff,audio/*';

const jingles = ref<TrackItem[] | null>(null);
const error = ref<string | null>(null);
async function load() {
  try {
    jingles.value = await playlistsApi.tracks('jingles');
    error.value = null;
  } catch {
    error.value = 'Could not load the jingles.';
  }
}
void load();

const name = computed(() => props.playlist.name);
/** The ticked jingles; no pick list = all of them. */
const picked = computed(() => {
  const all = jingles.value?.map((j) => j.id) ?? [];
  const picks = props.playlist.jingle_picks;
  return picks ? all.filter((id) => picks.includes(id)) : all;
});
const total = computed(() => jingles.value?.length ?? 0);
const allTicked = computed(() => total.value > 0 && picked.value.length === total.value);
const none = computed(() => props.playlist.jingles && total.value > 0 && !picked.value.length);
/** "3 of 5 play here · one after 20 min" */
const headText = computed(() =>
  props.playlist.jingles
    ? `${picked.value.length} of ${total.value} play here · one after ${props.playlist.jingle_minutes} min`
    : `${picked.value.length} of ${total.value} ticked · Jingles off`
);

function save(set: Partial<JingleSet>) {
  const p = props.playlist;
  // No pick list = all jingles, new ones too. It stays until a tick or "Tick new" off.
  const keep = p.jingle_picks === null && set.jingle_new !== false;
  const jingle_set: JingleSet = {
    jingle_minutes: p.jingle_minutes,
    jingle_picks: keep ? null : picked.value,
    jingle_new: p.jingle_new,
    ...set,
  };
  void props.change(() => playlistsApi.update(p.id, { jingle_set }));
}
const switchJingles = () =>
  void props.change(() =>
    playlistsApi.update(props.playlist.id, { jingles: !props.playlist.jingles })
  );
const tick = (id: number) =>
  save({
    jingle_picks: picked.value.includes(id)
      ? picked.value.filter((x) => x !== id)
      : [...picked.value, id],
  });
const tickAll = () =>
  save({ jingle_picks: allTicked.value ? [] : (jingles.value?.map((j) => j.id) ?? []) });

// ---------- the table ----------
const query = ref('');
const shown = computed(() => {
  const q = query.value.trim().toLowerCase();
  return jingles.value?.filter((j) => !q || j.title.toLowerCase().includes(q)) ?? [];
});
const playsHere = (j: TrackItem) => j.plays_in?.[props.playlist.id] ?? 0;
const others = computed(() => props.playlists.filter((p) => p.id !== props.playlist.id));
/** "Groove and House", "All 6 playlists" or "No other playlist". */
function alsoIn(j: TrackItem) {
  const names = others.value
    .filter((p) => p.jingles && (!p.jingle_picks || p.jingle_picks.includes(j.id)))
    .map((p) => p.name);
  if (!names.length) return 'No other playlist';
  if (names.length > 1 && names.length === others.value.length)
    return `All ${names.length} playlists`;
  return listText(names);
}

// ---------- add: one file after another ----------
const input = ref<HTMLInputElement | null>(null);
const dragging = ref(false);
const uploads = ref<{ file: File; percent: number }[]>([]);
const failed = ref<{ name: string; why: string }[]>([]);
let gone = false;

async function add(files: FileList | null | undefined) {
  dragging.value = false;
  if (!files?.length || !props.canChange) return;
  const running = uploads.value.length > 0;
  uploads.value.push(...[...files].map((file) => ({ file, percent: 0 })));
  if (running) return;
  while (uploads.value.length && !gone) {
    const next = uploads.value[0];
    try {
      const added = await playlistsApi.addTrack('jingles', next.file, (p) => (next.percent = p));
      // A jingle uploaded here is ticked here. Playlists without a pick list play it anyway.
      const picks = props.playlist.jingle_picks;
      await props.change(async () => {
        if (added.track_id && picks && !picks.includes(added.track_id))
          await playlistsApi.update(props.playlist.id, {
            jingle_set: {
              jingle_minutes: props.playlist.jingle_minutes,
              jingle_picks: [...picks, added.track_id],
            },
          });
      });
      await load();
    } catch (e) {
      failed.value.push({
        name: next.file.name,
        why: e instanceof Error ? e.message : 'The upload failed.',
      });
    }
    uploads.value.shift();
  }
}
function pickFiles(e: Event) {
  const field = e.target as HTMLInputElement;
  void add(field.files);
  field.value = '';
}

// ---------- remove: asks first ----------
const asking = ref<TrackItem | null>(null);
const removing = ref(false);
async function remove(j: TrackItem) {
  removing.value = true;
  const ok = await props.change(() => playlistsApi.removeTrack('jingles', j.id));
  removing.value = false;
  if (!ok) return;
  asking.value = null;
  jingles.value = jingles.value?.filter((x) => x.id !== j.id) ?? null;
}

onUnmounted(() => {
  gone = true;
  stopListening();
});
</script>

<template>
  <section aria-label="How jingles play" data-tour="pl-jingles-how">
    <div class="how">
      <div class="part">
        <div class="part-head">
          <span class="pl-label">Jingles</span>
          <OnOffSwitch
            :label="`Jingles in ${name}`"
            :on="playlist.jingles"
            :disabled="!canChange"
            @toggle="switchJingles"
          />
        </div>
        <p class="pl-text">
          {{
            playlist.jingles
              ? `Jingles play while ${name} plays.`
              : `No jingles while ${name} plays.`
          }}
        </p>
      </div>
      <div :class="['part', { dim: !playlist.jingles }]">
        <span class="pl-label">One jingle after</span>
        <div class="every">
          <StepButtons
            :value="playlist.jingle_minutes"
            :min="5"
            :max="120"
            :step="5"
            less="Fewer minutes between jingles"
            more="More minutes between jingles"
            :disabled="!canChange"
            @change="save({ jingle_minutes: $event })"
            >{{ playlist.jingle_minutes }} minutes</StepButtons
          >
        </div>
        <p class="pl-text">Then the running track ends first.</p>
      </div>
      <div :class="['part', { dim: !playlist.jingles }]">
        <label class="tick"
          ><input
            type="checkbox"
            :checked="playlist.jingle_new"
            :disabled="!canChange"
            @change="save({ jingle_new: !playlist.jingle_new })"
          />Tick new jingles here by themselves</label
        >
        <p class="pl-text">
          {{
            playlist.jingle_new
              ? 'Each new upload, from any playlist, plays here too.'
              : 'Only uploads made here get a tick.'
          }}
        </p>
      </div>
    </div>
  </section>

  <section
    :class="['all', { dim: !playlist.jingles, over: dragging }]"
    data-tour="pl-jingles-all"
    @dragover.prevent="dragging = canChange"
    @dragleave.self="dragging = false"
    @drop.prevent="add($event.dataTransfer?.files)"
  >
    <div class="board-card-head">
      <h2 class="board-card-title"><BoardIcon name="music" :size="16" />All jingles</h2>
      <span :class="['head-text', { bad: none }]">{{ headText }}</span>
      <label class="search"
        ><BoardIcon name="search" :size="16" /><span class="label sr-only">Search jingles</span
        ><input v-model="query" type="search" placeholder="Search title"
      /></label>
      <BaseButton data-tour="pl-jingles-add" :disabled="!canChange" @click="input?.click()"
        ><BoardIcon name="plus" :size="16" />Add jingles</BaseButton
      >
      <input ref="input" type="file" multiple hidden :accept="AUDIO" @change="pickFiles" />
    </div>
    <p v-if="none" class="field-error pad" role="alert">Tick a jingle, or switch Jingles off.</p>

    <div v-for="(u, i) in uploads" :key="i" class="upload pad">
      <span class="file">{{ u.file.name }}</span>
      <div
        role="progressbar"
        :aria-label="`Upload of ${u.file.name}`"
        aria-valuemin="0"
        aria-valuemax="100"
        :aria-valuenow="u.percent"
      >
        <i :style="{ width: `${u.percent}%` }"></i>
      </div>
      <span class="percent">{{ i ? 'waits' : `${u.percent} %` }}</span>
    </div>
    <div v-for="(f, i) in failed" :key="`f${i}`" class="failed pad" role="alert">
      <span
        ><b v-if="!f.why.includes(f.name)">{{ f.name }}: </b>{{ f.why }}</span
      >
      <button
        type="button"
        class="pl-icon-button"
        aria-label="Close this message"
        @click="failed.splice(i, 1)"
      >
        <BoardIcon name="close" />
      </button>
    </div>

    <p v-if="error" class="field-error pad" role="alert">{{ error }}</p>
    <div v-else-if="jingles && !jingles.length" class="none-yet">
      <p>No jingles yet</p>
      <p>Add the first one: Add jingles.</p>
    </div>
    <div v-else-if="jingles" class="table-box">
      <table>
        <thead>
          <tr>
            <th scope="col" class="title">
              <span class="head-tick"
                ><label class="tick"
                  ><input
                    type="checkbox"
                    :checked="allTicked"
                    :disabled="!canChange"
                    @change="tickAll"
                  /><span class="sr-only">Pick all jingles</span></label
                >Title</span
              >
            </th>
            <th scope="col" class="length">Length</th>
            <th scope="col" class="wide">Plays here</th>
            <th scope="col" class="wide">Also in</th>
            <th scope="col" class="wide">Added</th>
            <th scope="col" class="icon"><span class="sr-only">Listen</span></th>
            <th scope="col" class="icon"><span class="sr-only">Remove</span></th>
          </tr>
        </thead>
        <tbody>
          <tr v-for="j in shown" :key="j.id" :class="{ off: !picked.includes(j.id) }">
            <th scope="row" class="title">
              <label class="tick"
                ><input
                  type="checkbox"
                  :checked="picked.includes(j.id)"
                  :disabled="!canChange"
                  @change="tick(j.id)"
                />{{ j.title }}</label
              >
              <span class="narrow"
                >{{ playsHere(j) }} plays here · {{ alsoIn(j) }} · {{ j.added_by ?? '—' }}</span
              >
            </th>
            <td class="length">{{ setLength(j.length) }}</td>
            <td class="wide">{{ playsHere(j) }}</td>
            <td class="wide">{{ alsoIn(j) }}</td>
            <td class="wide">{{ j.added_by ?? '—' }}</td>
            <td class="icon"><ListenButton :track="j" /></td>
            <td class="icon">
              <button
                v-if="j.can_remove"
                type="button"
                class="pl-icon-button"
                :aria-label="`Remove ${j.title}`"
                :disabled="!canChange"
                @click="asking = j"
              >
                <BoardIcon name="close" />
              </button>
            </td>
          </tr>
        </tbody>
      </table>
    </div>
    <p class="pl-text pad">Drop audio files anywhere on this table. One file is one jingle.</p>
    <p class="pl-text pad">
      Jingles are one list for all playlists. A tick says if it plays in {{ name }}. × deletes it
      for every playlist.
    </p>
  </section>

  <ConfirmDialog
    v-if="asking"
    title="Remove jingle?"
    action="Remove"
    :busy="removing"
    @close="asking = null"
    @confirm="remove(asking)"
    >{{ asking.title }} is deleted for every playlist. This cannot be undone.</ConfirmDialog
  >
</template>

<style scoped>
.sr-only {
  position: absolute;
  width: 1px;
  height: 1px;
  overflow: hidden;
  clip: rect(0 0 0 0);
  white-space: nowrap;
}

.how {
  display: flex;
  flex-wrap: wrap;
}

.part {
  flex: 1 1 220px;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 8px;
  margin: -1px 0 0 -1px;
  padding: 14px 20px;
  border-top: 1px solid #2a2a42;
  border-left: 1px solid #2a2a42;
}

.part-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
}

.part .pl-text {
  margin: 0;
}

.every {
  color: #e4e4ee;
  font-weight: 600;
}

.dim {
  opacity: 0.6;
}

.all {
  border-top: 1px solid #2a2a42;
}

.all.over {
  box-shadow: inset 0 0 0 1px var(--color-primary);
}

.head-text {
  flex: 1 1 auto;
  color: #c8c8d4;
  font-size: 14px;
}

.head-text.bad {
  color: var(--color-error);
}

.search {
  display: flex;
  align-items: center;
  gap: 8px;
  min-height: 40px;
  padding: 0 12px;
  border: 1px solid #2a2a42;
  border-radius: var(--radius-lg);
  background: #06060f;
}

.search input {
  width: 160px;
  border: 0;
  background: none;
  color: #fff;
  font: inherit;
  outline: none;
}

.search:focus-within {
  border-color: var(--color-primary);
}

.pad {
  margin: 0;
  padding: 0 20px 12px;
}

.table-box + .pad,
.none-yet + .pad {
  padding-top: 12px;
}

.tick {
  display: inline-flex;
  align-items: center;
  gap: 12px;
  min-height: 40px;
  color: #fff;
  font-weight: 600;
  cursor: pointer;
}

input[type='checkbox'] {
  flex: none;
  width: 20px;
  height: 20px;
  margin: 0;
  accent-color: var(--color-primary);
}

.table-box {
  overflow-x: auto;
}

table {
  width: 100%;
  border-collapse: collapse;
}

th,
td {
  padding: 4px 12px;
  border-top: 1px solid #1e1e34;
  color: #c8c8d4;
  font-size: 14px;
  font-weight: 400;
  text-align: left;
}

thead th {
  color: #a8a8bc;
  font-size: 13px;
  font-weight: 700;
}

th.title {
  padding-left: 20px;
}

.head-tick {
  display: flex;
  align-items: center;
  gap: 12px;
}

.icon {
  width: 44px;
  padding: 0;
}

.length {
  font-weight: 700;
}

tr.off .tick,
tr.off td {
  color: #707088;
}

.narrow {
  display: none;
  color: #a8a8bc;
  font-size: 13px;
}

.none-yet {
  padding: 20px;
  color: #c8c8d4;
  text-align: center;
}

.none-yet p {
  margin: 4px 0;
}

.upload,
.failed {
  display: flex;
  align-items: center;
  gap: 10px;
  font-size: 14px;
}

.file {
  flex: 0 1 40%;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.upload [role='progressbar'] {
  flex: 1;
  height: 6px;
  border-radius: 3px;
  background: #22223a;
  overflow: hidden;
}

.upload i {
  display: block;
  height: 100%;
  background: var(--color-playlist);
}

.percent {
  width: 48px;
  color: #a8a8bc;
  text-align: right;
}

.failed {
  justify-content: space-between;
  color: var(--color-error);
}

/* Phones: tick, Title, Length and Listen; the rest stands under the title. */
@media (max-width: 640px) {
  .wide,
  td.icon:last-child,
  th.icon:last-child {
    display: none;
  }

  .narrow {
    display: block;
  }

  .board-card-head {
    flex-wrap: wrap;
    gap: 10px;
  }

  .head-text {
    flex-basis: 100%;
  }

  .search {
    flex: 1 1 0;
    min-width: 0;
  }

  .search input {
    width: 100%;
    min-width: 0;
  }
}
</style>

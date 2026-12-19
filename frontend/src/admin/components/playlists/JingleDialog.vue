<script setup lang="ts">
import { computed, onUnmounted, ref } from 'vue';
import { BaseButton } from '@shared/components';
import { playlistsApi, type JingleSet, type Playlist, type TrackItem } from '../../api';
import { setLength } from '../../episodeRow';
import BoardIcon from '../BoardIcon.vue';
import ListenButton from './ListenButton.vue';
import PlaylistDialog from './PlaylistDialog.vue';
import StepButtons from './StepButtons.vue';
import { stopListening } from './listen';

// Flow screen `playlist-jingle-set` (rev 132): the jingles of one playlist.
// How often and which ones play here, and the one list of jingles of all
// playlists: listen, add (drop or pick files) and remove. Adding and removing
// happen at once; Save keeps the minutes and the picks.
const props = defineProps<{
  playlist: Playlist;
  busy: boolean;
  canChange: boolean;
  /** Runs an upload or a removal and loads the playlists again. */
  change: (run: () => Promise<unknown>) => Promise<boolean>;
}>();
const emit = defineEmits<{ close: []; save: [set: JingleSet] }>();

const AUDIO = '.mp3,.wav,.flac,.aac,.m4a,.ogg,.aif,.aiff,audio/*';

const minutes = ref(props.playlist.jingle_minutes);
const all = ref(!props.playlist.jingle_picks);
const picked = ref<number[]>(props.playlist.jingle_picks ?? []);
const jingles = ref<TrackItem[] | null>(null);
const error = ref<string | null>(null);

async function load() {
  try {
    const list = await playlistsApi.tracks('jingles');
    // A jingle that is gone is no longer picked.
    picked.value = picked.value.filter((id) => list.some((j) => j.id === id));
    jingles.value = list;
    error.value = null;
  } catch {
    error.value = 'Could not load the jingles.';
  }
}
void load();

const none = computed(() => !all.value && !picked.value.length);
const count = computed(() =>
  all.value || !jingles.value || !picked.value.length
    ? 'Pick them one by one.'
    : `${picked.value.length} of ${jingles.value.length} picked`
);

function flip(id: number) {
  picked.value = picked.value.includes(id)
    ? picked.value.filter((x) => x !== id)
    : [...picked.value, id];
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
      // With Only some, a new jingle is ticked here.
      if (added.track_id && !picked.value.includes(added.track_id))
        picked.value.push(added.track_id);
      await load();
      await props.change(async () => undefined);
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

// ---------- remove: the row asks first ----------
const asking = ref<number | null>(null);
const removing = ref(false);

async function remove(j: TrackItem) {
  removing.value = true;
  const ok = await props.change(() => playlistsApi.removeTrack('jingles', j.id));
  removing.value = false;
  if (!ok) return;
  asking.value = null;
  jingles.value = jingles.value?.filter((x) => x.id !== j.id) ?? null;
  picked.value = picked.value.filter((x) => x !== j.id);
}

onUnmounted(() => {
  gone = true;
  stopListening();
});

function save() {
  if (none.value || props.busy) return;
  emit('save', { jingle_minutes: minutes.value, jingle_picks: all.value ? null : picked.value });
}
</script>

<template>
  <PlaylistDialog :title="`Jingles in ${playlist.name}`" size="md" @close="emit('close')">
    <div class="part">
      <span class="pl-label">One jingle after</span>
      <div class="every">
        <StepButtons
          :value="minutes"
          :min="5"
          :max="120"
          :step="5"
          less="Fewer minutes between jingles"
          more="More minutes between jingles"
          class="big"
          @change="minutes = $event"
          >{{ minutes }}</StepButtons
        >
        <span>minutes</span>
      </div>
      <p class="pl-text">Then the running track ends first.</p>
    </div>
    <div class="pl-rule"></div>
    <div class="part">
      <span id="which" class="pl-label">Which jingles</span>
      <div role="radiogroup" aria-labelledby="which">
        <div class="choice">
          <label
            ><input v-model="all" type="radio" name="which" :value="true" data-focus />All
            jingles</label
          ><small>New ones join by themselves.</small>
        </div>
        <div class="choice">
          <label><input v-model="all" type="radio" name="which" :value="false" />Only some</label
          ><small>{{ count }}</small>
        </div>
      </div>
      <p v-if="error" class="field-error" role="alert">{{ error }}</p>
      <p v-else-if="jingles && !jingles.length" class="pl-text">
        No jingles yet. Add the first one below.
      </p>
      <div v-else-if="jingles" :class="['picks', { none }]" role="group" aria-label="Jingles">
        <div v-for="j in jingles" :key="j.id" class="pick">
          <template v-if="asking === j.id">
            <span class="ask"
              >Delete <b>{{ j.title }}</b> for every playlist?</span
            >
            <BaseButton variant="secondary" @click="asking = null">Cancel</BaseButton>
            <BaseButton
              variant="secondary"
              class="quiet-danger"
              :disabled="removing"
              @click="remove(j)"
              ><BoardIcon name="trash" :size="16" />Delete</BaseButton
            >
          </template>
          <template v-else>
            <label
              ><input
                v-if="!all"
                type="checkbox"
                :checked="picked.includes(j.id)"
                @change="flip(j.id)"
              /><span class="name">{{ j.title }}</span></label
            ><span class="length">{{ setLength(j.length) }}</span>
            <ListenButton :track="j" />
            <button
              v-if="j.can_remove"
              type="button"
              class="pl-icon-button"
              :aria-label="`Remove ${j.title}`"
              :disabled="!canChange"
              @click="asking = j.id"
            >
              <BoardIcon name="close" />
            </button>
          </template>
        </div>
      </div>
      <p v-if="none && jingles?.length" class="field-error" role="alert">Pick a jingle</p>

      <div
        :class="['drop', { over: dragging }]"
        @dragover.prevent="dragging = canChange"
        @dragleave="dragging = false"
        @drop.prevent="add($event.dataTransfer?.files)"
      >
        <BoardIcon name="upload" :size="20" />
        <span>Drop jingles here. One file is one jingle.</span>
        <BaseButton variant="secondary" :disabled="!canChange" @click="input?.click()"
          >Pick files</BaseButton
        >
        <input ref="input" type="file" multiple hidden :accept="AUDIO" @change="pickFiles" />
      </div>
      <div v-for="(u, i) in uploads" :key="i" class="upload">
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
      <div v-for="(f, i) in failed" :key="`f${i}`" class="failed" role="alert">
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
      <p class="pl-text">Jingles are one list for all playlists.</p>
    </div>
    <div class="pl-actions">
      <BaseButton variant="secondary" @click="emit('close')">Cancel</BaseButton>
      <BaseButton :disabled="none || busy" @click="save">Save</BaseButton>
    </div>
  </PlaylistDialog>
</template>

<style scoped>
.part {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.every {
  display: flex;
  align-items: center;
  gap: 12px;
  color: #e4e4ee;
  font-weight: 600;
}

.big :deep(.value) {
  font-size: 28px;
  line-height: 1;
}

.choice {
  padding: 4px 0;
}

.choice label {
  display: flex;
  align-items: center;
  gap: 12px;
  min-height: 36px;
  color: #e4e4ee;
  font-weight: 600;
  cursor: pointer;
}

.choice small {
  display: block;
  padding-left: 32px;
  color: #a8a8bc;
  font-size: 13px;
}

input[type='radio'],
input[type='checkbox'] {
  flex: none;
  width: 20px;
  height: 20px;
  margin: 0;
  accent-color: var(--color-primary);
}

.picks {
  margin: 0;
  padding: 0 2px 0 12px;
  border: 1px solid #2a2a42;
  border-radius: var(--radius-lg);
  background: #06060f;
}

.picks.none {
  border-color: var(--color-error);
}

.pick {
  display: flex;
  align-items: center;
  gap: 6px;
  min-height: 48px;
}

.pick + .pick {
  border-top: 1px solid #1e1e34;
}

.picks label {
  flex: 1;
  min-width: 0;
  display: flex;
  align-items: center;
  gap: 12px;
  min-height: 44px;
  color: #fff;
  font-weight: 600;
  cursor: pointer;
}

.name {
  flex: 1;
  min-width: 0;
  overflow-wrap: anywhere;
}

.length {
  color: #b0b0c4;
  font: 700 13px var(--font-family);
}

.ask {
  flex: 1;
  min-width: 0;
  color: #e4e4ee;
  overflow-wrap: anywhere;
}

.drop {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 10px 14px;
  padding: 14px 16px;
  border: 1px dashed #5c5c78;
  border-radius: var(--radius-lg);
  color: #c8c8d4;
}

.drop span {
  flex: 1 1 180px;
}

.drop.over {
  border-color: var(--color-primary);
  background: #1a1800;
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
</style>

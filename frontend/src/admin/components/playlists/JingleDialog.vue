<script setup lang="ts">
import { computed, onUnmounted, ref } from 'vue';
import { BaseButton } from '@shared/components';
import { playlistsApi, type JingleSet, type Playlist, type TrackItem } from '../../api';
import { setLength } from '../../episodeRow';
import ListenButton from './ListenButton.vue';
import PlaylistDialog from './PlaylistDialog.vue';
import StepButtons from './StepButtons.vue';
import { stopListening } from './listen';

// Flow screen `playlist-jingle-set` (rev 120): how often and which jingles
// play in one playlist.
const props = defineProps<{ playlist: Playlist; busy: boolean }>();
const emit = defineEmits<{ close: []; save: [set: JingleSet] }>();

const minutes = ref(props.playlist.jingle_minutes);
const all = ref(!props.playlist.jingle_picks);
const picked = ref<number[]>(props.playlist.jingle_picks ?? []);
const jingles = ref<TrackItem[] | null>(null);
const error = ref<string | null>(null);

playlistsApi
  .tracks('jingles')
  .then((list) => {
    jingles.value = list;
    // A jingle that is gone is no longer picked.
    picked.value = picked.value.filter((id) => list.some((j) => j.id === id));
  })
  .catch(() => (error.value = 'Could not load the jingles.'));
onUnmounted(stopListening);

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
function save() {
  if (none.value || props.busy) return;
  emit('save', { jingle_minutes: minutes.value, jingle_picks: all.value ? null : picked.value });
}
</script>

<template>
  <PlaylistDialog :title="`Jingles in ${playlist.name}`" @close="emit('close')">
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
      <div
        v-else-if="!all && jingles"
        :class="['picks', { none }]"
        role="group"
        aria-label="Jingles"
      >
        <div v-for="j in jingles" :key="j.id" class="pick">
          <label
            ><input type="checkbox" :checked="picked.includes(j.id)" @change="flip(j.id)" /><span
              class="name"
              >{{ j.title }}</span
            ></label
          ><span class="length">{{ setLength(j.length) }}</span>
          <ListenButton :track="j" />
        </div>
      </div>
      <p v-if="none" class="field-error" role="alert">Pick a jingle</p>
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
</style>

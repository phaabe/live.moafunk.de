<script setup lang="ts">
import { computed, onMounted, ref } from 'vue';
import { BaseButton } from '@shared/components';
import { playlistsApi, type Playlist, type PlaylistSettings } from '../api';
import { useFlash } from '../composables/useFlash';
import BoardIcon from '../components/BoardIcon.vue';
import OnOffSwitch from '../components/playlists/OnOffSwitch.vue';
import StepButtons from '../components/playlists/StepButtons.vue';

// Flow screen `admin-playlist-settings` (rev 120, admins only): the standard
// playlist, how new playlists start, and what counts for every playlist.

const flash = useFlash();
const playlists = ref<Playlist[]>([]);
const saved = ref<PlaylistSettings | null>(null);
const draft = ref<PlaylistSettings | null>(null);
const error = ref<string | null>(null);
const busy = ref(false);

async function load() {
  try {
    const [info, settings] = await Promise.all([playlistsApi.info(), playlistsApi.settings()]);
    playlists.value = info.playlists;
    saved.value = settings;
    draft.value = { ...settings };
    error.value = null;
  } catch (e) {
    error.value = e instanceof Error ? e.message : 'Could not load the playlist settings.';
  }
}
onMounted(load);

const same = computed(
  () =>
    !draft.value ||
    (Object.keys(draft.value) as (keyof PlaylistSettings)[]).every(
      (k) => draft.value![k] === saved.value![k]
    )
);
/** Fade and loudness need a restart of the player. */
const restart = computed(
  () =>
    !!draft.value &&
    (draft.value.fade !== saved.value!.fade ||
      draft.value.same_loudness !== saved.value!.same_loudness)
);
const off = (n: number, unit: string) => (n ? `${n} ${unit}` : 'Off');

async function save() {
  if (same.value || busy.value || !draft.value) return;
  busy.value = true;
  try {
    await playlistsApi.saveSettings(draft.value);
    saved.value = { ...draft.value };
    flash.success('Playlist settings saved.');
  } catch (e) {
    flash.error(e instanceof Error ? e.message : 'That did not work.', 8000);
  } finally {
    busy.value = false;
  }
}
</script>

<template>
  <div class="host-page settings">
    <div>
      <h1 class="page-title">Playlist settings</h1>
      <p class="pl-text">For the whole station. Only admins see this page.</p>
    </div>
    <p v-if="error" class="field-error" role="alert">{{ error }}</p>
    <template v-if="draft">
      <section class="board-card" data-tour="pl-set-empty">
        <div class="board-card-head">
          <h2 class="board-card-title"><BoardIcon name="clock" :size="16" />Empty hours</h2>
        </div>
        <div class="pl-col">
          <label class="pl-field"
            ><span class="label">Standard playlist</span
            ><select v-model="draft.standard">
              <option v-for="p in playlists" :key="p.id" :value="p.id">{{ p.name }}</option>
              <option :value="null">Nothing: off air</option>
            </select></label
          >
          <p class="pl-text">
            {{
              draft.standard === null
                ? 'Nothing plays when no playlist is planned. The station is off air then.'
                : 'Plays whenever no playlist is planned.'
            }}
          </p>
        </div>
      </section>

      <section class="board-card" data-tour="pl-set-new">
        <div class="board-card-head">
          <h2 class="board-card-title"><BoardIcon name="plus" :size="16" />New playlists</h2>
          <span class="head-text">How they start</span>
        </div>
        <div class="rows">
          <div class="row">
            <span class="text">Shuffle<small>Mixes the tracks and jingles.</small></span>
            <OnOffSwitch
              label="Shuffle in new playlists"
              :on="draft.shuffle"
              @toggle="draft.shuffle = !draft.shuffle"
            />
          </div>
          <div class="row">
            <span class="text">Jingles<small>All jingles play.</small></span>
            <OnOffSwitch
              label="Jingles in new playlists"
              :on="draft.jingles"
              @toggle="draft.jingles = !draft.jingles"
            />
          </div>
          <div v-if="draft.jingles" class="row">
            <span class="text"
              >One jingle after<small>Then the running track ends first.</small></span
            >
            <StepButtons
              :value="draft.jingle_minutes"
              :min="5"
              :max="120"
              :step="5"
              less="Less: minutes between jingles"
              more="More: minutes between jingles"
              @change="draft.jingle_minutes = $event"
              >{{ draft.jingle_minutes }} min</StepButtons
            >
          </div>
        </div>
      </section>

      <section class="board-card" data-tour="pl-set-all">
        <div class="board-card-head">
          <h2 class="board-card-title"><BoardIcon name="music" :size="16" />All playlists</h2>
          <span class="head-text">Counts for every playlist</span>
        </div>
        <div class="rows">
          <div class="row">
            <span class="text"
              >Fade between tracks<small>How long one track runs into the next.</small></span
            >
            <StepButtons
              :value="draft.fade"
              :min="0"
              :max="10"
              :step="1"
              less="Less: fade between tracks"
              more="More: fade between tracks"
              @change="draft.fade = $event"
              >{{ off(draft.fade, 'sec') }}</StepButtons
            >
          </div>
          <div class="row">
            <span class="text"
              >Same loudness<small>Quiet tracks get louder, loud tracks get quieter.</small></span
            >
            <OnOffSwitch
              label="Same loudness for all tracks"
              :on="draft.same_loudness"
              @toggle="draft.same_loudness = !draft.same_loudness"
            />
          </div>
          <div class="row">
            <span class="text"
              >Same artist again after<small
                >Only if the playlist has other artists left.</small
              ></span
            >
            <StepButtons
              :value="draft.artist_minutes"
              :min="0"
              :max="240"
              :step="30"
              less="Less: time until the same artist plays again"
              more="More: time until the same artist plays again"
              @change="draft.artist_minutes = $event"
              >{{ off(draft.artist_minutes, 'min') }}</StepButtons
            >
          </div>
        </div>
      </section>

      <div class="save">
        <p v-if="restart" class="warn" role="status">
          Saving restarts the music. Listeners hear the backup track for a few seconds.
        </p>
        <BaseButton :disabled="same || busy" @click="save">Save</BaseButton>
      </div>
    </template>
  </div>
</template>

<style scoped>
.settings {
  width: 100%;
  max-width: 720px;
  margin: 0 auto;
}

.head-text {
  color: #a8a8bc;
  font-size: 13px;
}

.board-card-title svg {
  color: #b7a3ff;
}

.rows {
  padding: 4px 16px;
}

.row {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px 16px;
  padding: 12px 0;
}

.row + .row {
  border-top: 1px solid #22223a;
}

.text {
  flex: 1 1 200px;
  min-width: 0;
  color: #fff;
  font-weight: 600;
}

.text small {
  display: block;
  color: #a8a8bc;
  font-size: var(--font-size-sm);
  font-weight: 400;
}

.row :deep(.value) {
  min-width: 92px;
}

.save {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: flex-end;
  gap: 12px 16px;
}

.warn {
  flex: 1 1 260px;
  margin: 0;
  color: #fbbf24;
  font-size: var(--font-size-sm);
}
</style>

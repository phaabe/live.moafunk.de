<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue';
import { BaseButton } from '@shared/components';
import { playlistsApi, type Playlist, type PlaylistSettings } from '../api';
import { useFlash } from '../composables/useFlash';
import BoardIcon from '../components/BoardIcon.vue';
import OnOffSwitch from '../components/playlists/OnOffSwitch.vue';
import StepButtons from '../components/playlists/StepButtons.vue';
import { variantColor } from '../components/playlists/variants';

// Flow screen `admin-playlist-settings` (rev 122, admins only): the standard
// playlist (whole, or some of its variants together, never random), how new
// playlists start, and what counts for every playlist.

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
    saved.value = { ...settings, standard_variants: settings.standard_variants ?? [] };
    draft.value = { ...saved.value, standard_variants: [...saved.value.standard_variants] };
    variantsMode.value = draft.value.standard_variants.length > 0;
    error.value = null;
  } catch (e) {
    error.value = e instanceof Error ? e.message : 'Could not load the playlist settings.';
  }
}
onMounted(load);

const same = computed(
  () => !draft.value || JSON.stringify(draft.value) === JSON.stringify(saved.value)
);

/** The standard plays some of its variants together. */
const variantsMode = ref(false);
const standardPlaylist = computed(() =>
  playlists.value.find((p) => p.id === draft.value?.standard)
);
watch(
  () => draft.value?.standard,
  (_, before) => {
    if (before === undefined || !draft.value) return;
    draft.value.standard_variants = [];
    variantsMode.value = false;
  }
);
function setMode(on: boolean) {
  variantsMode.value = on;
  if (!on) draft.value!.standard_variants = [];
}
function toggleVariant(v: number) {
  const ids = draft.value!.standard_variants;
  draft.value!.standard_variants = ids.includes(v)
    ? ids.filter((x) => x !== v)
    : [...ids, v].sort((a, b) => a - b);
}
const noVariant = computed(() => variantsMode.value && !draft.value?.standard_variants.length);
/** Fade and loudness need a restart of the player. */
const restart = computed(
  () =>
    !!draft.value &&
    (draft.value.fade !== saved.value!.fade ||
      draft.value.same_loudness !== saved.value!.same_loudness)
);
const off = (n: number, unit: string) => (n ? `${n} ${unit}` : 'Off');

async function save() {
  if (same.value || busy.value || !draft.value || noVariant.value) return;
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
          <template v-if="standardPlaylist?.variants.length">
            <div class="modes">
              <label class="mode"
                ><input
                  type="radio"
                  name="standard-mode"
                  :checked="!variantsMode"
                  @change="setMode(false)"
                />Whole playlist</label
              >
              <label class="mode"
                ><input
                  type="radio"
                  name="standard-mode"
                  :checked="variantsMode"
                  @change="setMode(true)"
                />Variants</label
              >
            </div>
            <template v-if="variantsMode">
              <div class="vchips">
                <button
                  v-for="v in standardPlaylist.variants"
                  :key="v.id"
                  type="button"
                  :class="['vchip', { on: draft.standard_variants.includes(v.id) }]"
                  :style="{ '--c': variantColor(standardPlaylist, v.id) }"
                  :aria-pressed="draft.standard_variants.includes(v.id)"
                  @click="toggleVariant(v.id)"
                >
                  <i aria-hidden="true"></i>{{ v.name }} · {{ v.tracks }}
                </button>
              </div>
              <p :class="['pl-text', { 'field-error': noVariant }]">
                {{ noVariant ? 'Pick a variant.' : 'All ticked ones play mixed together.' }}
              </p>
            </template>
          </template>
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
        <BaseButton :disabled="same || busy || noVariant" @click="save">Save</BaseButton>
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

.modes {
  display: flex;
  flex-wrap: wrap;
  gap: 4px 20px;
}

.mode {
  display: flex;
  align-items: center;
  gap: 10px;
  min-height: 44px;
  font-weight: 600;
  cursor: pointer;
}

.mode input {
  width: 20px;
  height: 20px;
  margin: 0;
  accent-color: #b7a3ff;
}

.vchips {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}

.vchip {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  height: 36px;
  padding: 0 12px;
  border: 1px solid #34344c;
  border-radius: 18px;
  background: #06060f;
  color: #c8c8d4;
  font: 700 14px var(--font-ui);
  cursor: pointer;
}

.vchip i {
  width: 10px;
  height: 10px;
  border-radius: 50%;
  background: var(--c);
}

.vchip.on {
  border-color: var(--c);
  background: #1d1d36;
  color: #fff;
  box-shadow: inset 0 0 0 1px var(--c);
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

<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue';
import { BaseButton } from '@shared/components';
import { playlistsApi, type JingleSet, type Playlist, type PlaylistSettings } from '../api';
import { useFlash } from '../composables/useFlash';
import { usePlaylists } from '../composables/usePlaylists';
import BoardIcon from '../components/BoardIcon.vue';
import JingleDialog from '../components/playlists/JingleDialog.vue';
import OnOffSwitch from '../components/playlists/OnOffSwitch.vue';
import PatternCover from '../components/playlists/PatternCover.vue';
import StepButtons from '../components/playlists/StepButtons.vue';
import TrackList from '../components/playlists/TrackList.vue';
import { variantColor } from '../components/playlists/variants';
import { jingleText } from '../components/playlists/weekPlan';

// Flow screen `admin-playlist-settings` (rev 122, 132, admins only): the
// standard playlist (whole, or some of its variants together, never random),
// how new playlists start, the jingles of every playlist and their order, and
// what counts for every playlist. The jingle switches, the pencil popup and
// the order act at once; the rest waits for Save.

const flash = useFlash();
const { info, change, canChange } = usePlaylists();
const playlists = computed(() => info.value?.playlists ?? []);
const saved = ref<PlaylistSettings | null>(null);
const draft = ref<PlaylistSettings | null>(null);
const error = ref<string | null>(null);
const busy = ref(false);

async function load() {
  try {
    const settings = await playlistsApi.settings();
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

// ---------- jingles of every playlist ----------
const editing = ref<number | null>(null);
const jingleBusy = ref(false);
const edited = computed(() => playlists.value.find((p) => p.id === editing.value));

function toggleJingles(p: Playlist) {
  const jingles = !p.jingles;
  void change(
    () => playlistsApi.update(p.id, { jingles }),
    () => (p.jingles = jingles)
  );
}
async function saveJingles(jingle_set: JingleSet) {
  const p = edited.value!;
  jingleBusy.value = true;
  const ok = await change(() => playlistsApi.update(p.id, { jingle_set }));
  jingleBusy.value = false;
  if (ok) editing.value = null;
}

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
        </div>
      </section>

      <section class="board-card" data-tour="pl-set-jingles">
        <div class="board-card-head">
          <h2 class="board-card-title"><BoardIcon name="jingle" :size="16" />Jingles</h2>
          <span class="head-text">Short clips between the tracks</span>
        </div>
        <template v-if="playlists.length">
          <h3 class="sub">Jingles in</h3>
          <ul class="lists">
            <li v-for="p in playlists" :key="p.id">
              <PatternCover :id="p.id" :name="p.name" class="cover" />
              <span class="list-text"
                ><router-link :to="{ name: 'playlist', params: { id: p.id } }">{{
                  p.name
                }}</router-link
                ><small>{{ p.jingles ? jingleText(p) : 'No jingles' }}</small></span
              >
              <OnOffSwitch
                :label="`Jingles in ${p.name}`"
                :on="p.jingles"
                :disabled="!canChange"
                @toggle="toggleJingles(p)"
              />
              <button
                type="button"
                class="pl-icon-button"
                :aria-label="`Jingle settings of ${p.name}`"
                :disabled="!canChange"
                @click="editing = p.id"
              >
                <BoardIcon name="pencil" />
              </button>
            </li>
          </ul>
        </template>
        <h3 class="sub">New playlists</h3>
        <div class="rows">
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

      <TrackList
        v-if="info"
        owner="jingles"
        title="All jingles"
        noun="jingle"
        drop-text=""
        :size="info.jingles"
        :can-change="canChange"
        sortable
        no-upload
        :change="change"
      >
        <template #empty>Add them on a playlist: Manage jingles.</template>
        <template #foot
          >Drag a jingle to move it. Playlists with Shuffle off play the jingles in this
          order.</template
        >
      </TrackList>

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
    <JingleDialog
      v-if="edited"
      :playlist="edited"
      :busy="jingleBusy"
      :can-change="canChange"
      :change="change"
      @close="editing = null"
      @save="saveJingles"
    />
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

.sub {
  margin: 0;
  padding: 12px 20px 0;
  color: #a8a8bc;
  font: 700 11px var(--font-ui);
  letter-spacing: 0.08em;
  text-transform: uppercase;
}

.lists {
  margin: 0;
  padding: 4px 8px 8px 20px;
  list-style: none;
}

.lists li {
  display: flex;
  align-items: center;
  gap: 10px;
  min-height: 64px;
}

.lists .cover {
  width: 36px;
  height: 36px;
  border-radius: var(--radius-lg);
}

.list-text {
  flex: 1;
  min-width: 0;
}

.list-text a {
  display: block;
  overflow-wrap: anywhere;
  color: #fff;
  font-weight: 700;
  line-height: 1.3;
  text-decoration: none;
}

.list-text small {
  display: block;
  color: #a8a8bc;
  font-size: 13px;
  line-height: 1.35;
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

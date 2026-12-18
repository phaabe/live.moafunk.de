<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { playlistsApi, type Playlist, type PlaylistSlot, type TrackItem } from '../../api';
import { pickError, variantColor, variantsOf } from './variants';
import { countText } from './weekPlan';

// "What plays" of Add to the week and Taken by (flow rev 122, 123): the whole
// playlist, its variants together, or one random variant each time, and the
// line that says how it shows in the week plan.
const props = defineProps<{ playlist: Playlist | undefined }>();
const target = defineModel<PlaylistSlot['target']>('target', { required: true });
const ids = defineModel<number[]>('variants', { required: true });

const variants = computed(() => props.playlist?.variants ?? []);
function pick(t: PlaylistSlot['target']) {
  target.value = t;
  if (t === 'all') ids.value = [];
}
function toggle(v: number) {
  ids.value = ids.value.includes(v) ? ids.value.filter((x) => x !== v) : [...ids.value, v];
}

/** The tracks of the playlist, for the count of variants together (a track in two counts once). */
const tracks = ref<TrackItem[] | null>(null);
watch(
  () => (target.value === 'variants' ? props.playlist?.id : undefined),
  async (id) => {
    tracks.value = null;
    if (id === undefined) return;
    try {
      const list = await playlistsApi.tracks(id);
      if (props.playlist?.id === id) tracks.value = list;
    } catch (e) {
      console.error('Failed to load the tracks:', e);
    }
  },
  { immediate: true }
);
const picked = computed(() => variantsOf(props.playlist, ids.value));
const together = computed(() =>
  tracks.value
    ? tracks.value.filter((t) => t.variants?.some((v) => ids.value.includes(v))).length
    : picked.value.reduce((n, v) => n + v.tracks, 0)
);
const error = computed(() => pickError(target.value, picked.value.length));
/** How it shows in the week plan. */
const showsAs = computed(() => {
  const name = props.playlist?.name ?? '';
  if (target.value === 'variants' && picked.value.length)
    return `${name} · ${picked.value.map((v) => v.name).join(' + ')} · ${countText(together.value, 'track')}`;
  if (target.value === 'random' && picked.value.length >= 2)
    return `${name} · random. On air: ${name} · random: ${picked.value[0].name}`;
  return name;
});
</script>

<template>
  <fieldset>
    <legend class="pl-label">What plays</legend>
    <div class="whats">
      <div :class="['what', { on: target === 'all' }]" @click="pick('all')">
        <label
          ><input
            type="radio"
            name="target"
            :checked="target === 'all'"
            @change="pick('all')"
          />Whole playlist</label
        >
        <small v-if="target === 'all'">{{
          `All ${countText(playlist?.tracks ?? 0, 'track')}`
        }}</small>
      </div>
      <template v-if="variants.length">
        <div :class="['what', { on: target === 'variants' }]" @click="pick('variants')">
          <label
            ><input
              type="radio"
              name="target"
              :checked="target === 'variants'"
              @change="pick('variants')"
            />Variants</label
          >
          <small v-if="target === 'variants'"
            >All tracks of the ones you pick, mixed together</small
          >
        </div>
        <div :class="['what', { on: target === 'random' }]" @click="pick('random')">
          <label
            ><input
              type="radio"
              name="target"
              :checked="target === 'random'"
              @change="pick('random')"
            />One random variant</label
          >
          <small v-if="target === 'random'"
            >Each time this starts, one is picked. All its tracks play.</small
          >
        </div>
      </template>
    </div>
    <div v-if="target !== 'all'" class="vchips">
      <button
        v-for="v in variants"
        :key="v.id"
        type="button"
        :class="['vchip', { on: ids.includes(v.id) }]"
        :style="{ '--c': variantColor(playlist!, v.id) }"
        :aria-pressed="ids.includes(v.id)"
        @click="toggle(v.id)"
      >
        <i aria-hidden="true"></i>{{ v.name }} · {{ v.tracks }}
      </button>
    </div>
    <p :class="['shows-as', { bad: error }]">
      {{ error ?? `Shows as: ${showsAs}` }}
    </p>
  </fieldset>
</template>

<style scoped>
fieldset {
  margin: 0;
  padding: 0;
  border: 0;
}

legend {
  padding: 0;
  margin-bottom: 6px;
}

.whats {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
}

.what {
  flex: 1 1 140px;
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 4px 10px;
  min-height: 44px;
  padding: 10px 12px;
  border: 1px solid #34344c;
  border-radius: var(--radius-lg);
  background: #06060f;
  font-weight: 700;
  cursor: pointer;
}

.what.on {
  border-color: #b7a3ff;
  background: #17123a;
}

.what label {
  display: flex;
  align-items: center;
  gap: 10px;
  cursor: pointer;
}

.what input {
  width: 20px;
  height: 20px;
  margin: 0;
  accent-color: #b7a3ff;
}

.what small {
  flex-basis: 100%;
  color: #c8c8d4;
  font-size: 13px;
  font-weight: 400;
}

.vchips {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  margin-top: 10px;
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

.shows-as {
  margin: 10px 0 0;
  color: #d3c5ff;
  font-size: var(--font-size-sm);
  font-weight: 600;
}

.shows-as.bad {
  color: var(--color-error);
}
</style>

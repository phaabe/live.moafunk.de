<script setup lang="ts">
import { computed } from 'vue';
import type { Playlist, PlaylistSlot } from '../../api';
import BoardIcon from '../BoardIcon.vue';
import OnOffSwitch from './OnOffSwitch.vue';
import PatternCover from './PatternCover.vue';
import { playsLine, sizeText } from './weekPlan';

// One playlist on Playlists: cover, name, size, when it plays, and the two
// switches. Only its name opens it, so a switch is never hit by mistake.
const props = defineProps<{
  playlist: Playlist;
  slots: PlaylistSlot[];
  playing: boolean;
  canChange: boolean;
}>();
defineEmits<{ toggle: [key: 'shuffle' | 'jingles'] }>();

const plays = computed(() => playsLine(props.playlist, props.slots));
const idle = computed(() => plays.value === 'Not planned');
const meta = computed(() =>
  [sizeText(props.playlist.tracks, props.playlist.seconds), props.playlist.created_by]
    .filter(Boolean)
    .join(' · ')
);
</script>

<template>
  <section
    :class="['board-card', 'pl-item', { playing, idle }]"
    :aria-label="playlist.name"
    data-tour="pl-card"
  >
    <PatternCover :name="playlist.name" class="cover" />
    <div class="body">
      <div class="top">
        <div>
          <h3>
            <router-link :to="{ name: 'playlist', params: { id: playlist.id } }"
              ><span>{{ playlist.name }}</span
              ><BoardIcon name="chevron" :size="22"
            /></router-link>
          </h3>
          <p class="meta">{{ meta }}</p>
        </div>
        <span v-if="playing" class="pl-tag playing"
          ><BoardIcon name="music" :size="12" />Playing now</span
        >
        <span v-if="playlist.standard" class="pl-tag">Standard</span>
      </div>
      <dl class="fact">
        <div>
          <dt class="pl-label"><BoardIcon name="clock" :size="14" />Plays</dt>
          <dd>{{ plays }}</dd>
        </div>
      </dl>
      <div class="fact">
        <span class="pl-label"><BoardIcon name="shuffle" :size="14" />Shuffle</span>
        <OnOffSwitch
          :label="`Shuffle in ${playlist.name}`"
          :on="playlist.shuffle"
          :disabled="!canChange"
          @toggle="$emit('toggle', 'shuffle')"
        />
      </div>
      <div class="fact">
        <span class="pl-label"><BoardIcon name="jingle" :size="14" />Jingles</span>
        <OnOffSwitch
          :label="`Jingles in ${playlist.name}`"
          :on="playlist.jingles"
          :disabled="!canChange"
          @toggle="$emit('toggle', 'jingles')"
        />
      </div>
    </div>
  </section>
</template>

<style scoped>
.pl-item {
  display: flex;
  flex-direction: column;
}

.host-page .pl-item.playing {
  border-color: var(--color-playlist);
}

.host-page .pl-item .cover {
  height: 88px;
  border-radius: 0;
}

.idle .cover {
  opacity: 0.35;
}

.body {
  flex: 1;
  display: flex;
  flex-direction: column;
  padding: 14px 20px 8px;
}

.top {
  flex: 1;
  display: flex;
  align-items: flex-start;
  gap: 8px;
  margin-bottom: 12px;
}

.top > div {
  flex: 1;
  min-width: 0;
}

h3 {
  margin: 0;
  font: 700 26px/1.15 var(--font-family);
}

h3 a {
  color: #fff;
  overflow-wrap: anywhere;
  text-decoration: none;
}

h3 svg {
  margin-left: 4px;
  color: var(--color-primary);
  vertical-align: -2px;
}

.meta {
  margin: 4px 0 0;
  color: #a0a0b4;
  font-size: 13px;
  font-weight: 600;
}

.fact,
dl.fact > div {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 16px;
  min-height: 44px;
  margin: 0;
}

.fact {
  border-top: 1px solid #22223a;
}

dl.fact > div {
  flex: 1;
}

.fact .pl-label {
  display: inline-flex;
  align-items: center;
  gap: 7px;
}

.fact dd {
  margin: 0;
  color: #e4e4ee;
  font-size: var(--font-size-sm);
  font-weight: 600;
  text-align: right;
}

.idle .fact dd {
  color: #a8a8bc;
}
</style>

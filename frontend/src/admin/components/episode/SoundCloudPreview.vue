<script setup lang="ts">
import { ref, watch } from 'vue';
import { showsApi, type SoundCloudTrackPreview } from '../../api';

// The right half of the open SoundCloud row (#1082): the track as it is on
// SoundCloud now, read from SoundCloud: cover, title, description and its link.
// The link changes with the privacy and with a new upload, so it loads again then.

const props = defineProps<{ showId: number; link: string }>();

const track = ref<SoundCloudTrackPreview | null>(null);
const state = ref<'loading' | 'ok' | 'failed'>('loading');

let loadId = 0;
async function load() {
  const id = ++loadId;
  state.value = 'loading';
  try {
    const result = await showsApi.soundCloudTrack(props.showId);
    if (id !== loadId) return;
    track.value = result;
    state.value = 'ok';
  } catch {
    if (id === loadId) state.value = 'failed';
  }
}
watch(() => [props.showId, props.link], load, { immediate: true });
</script>

<template>
  <div class="scp" :aria-busy="state === 'loading'">
    <img
      v-if="state === 'ok' && track?.artwork_url"
      class="scp-cover"
      :src="track.artwork_url"
      alt="Track cover"
    />
    <span v-else class="scp-cover none" aria-hidden="true">
      <svg width="40" height="34" viewBox="0 0 26 24">
        <path d="M3 14v3M6.5 11v6M10 9v8M13.5 7.5V17" />
        <path d="M16.5 8a5 5 0 0 1 5 4.6 2.6 2.6 0 0 1-1 4.4h-3.5" />
      </svg>
    </span>
    <div class="scp-text">
      <template v-if="state === 'ok' && track">
        <p class="scp-title">{{ track.title || 'Untitled track' }}</p>
        <p v-if="track.description" class="scp-desc">{{ track.description }}</p>
      </template>
      <p v-else class="scp-note">
        {{ state === 'loading' ? 'Loading the track…' : 'No preview right now.' }}
      </p>
      <a :href="link" target="_blank" rel="noopener" class="scp-link">Open on SoundCloud</a>
    </div>
  </div>
</template>

<style scoped>
.scp {
  display: flex;
  gap: 16px;
  min-width: 0;
  padding: 14px;
  border: 1px solid #2a2a42;
  border-radius: 10px;
  background: #06060f;
}

.scp-cover {
  flex: none;
  width: 140px;
  height: 140px;
  border-radius: 6px;
  object-fit: cover;
}

.scp-cover.none {
  display: flex;
  align-items: center;
  justify-content: center;
  background: #151530;
}

.scp-cover.none svg {
  fill: none;
  stroke: #ff8a3d;
  stroke-width: 2;
  stroke-linecap: round;
  stroke-linejoin: round;
}

.scp-text {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 8px;
  min-width: 0;
}

.scp-title {
  margin: 0;
  font-size: 16px;
  font-weight: 700;
  color: #fff;
  overflow-wrap: anywhere;
}

/* The description keeps its line breaks; the first lines are enough here. */
.scp-desc {
  display: -webkit-box;
  margin: 0;
  overflow: hidden;
  font-size: 13px;
  line-height: 1.5;
  color: #a8a8bc;
  white-space: pre-line;
  overflow-wrap: anywhere;
  -webkit-box-orient: vertical;
  -webkit-line-clamp: 5;
  line-clamp: 5;
}

.scp-note {
  margin: 0;
  font-size: 14px;
  color: #a8a8bc;
}

.scp-link {
  margin-top: auto;
  color: var(--color-primary);
  font-size: 14px;
}

.scp-link:hover {
  color: #fff;
}

.scp-link:focus-visible {
  outline: 2px solid var(--color-primary);
  outline-offset: 2px;
}

@media (max-width: 480px) {
  .scp-cover {
    width: 88px;
    height: 88px;
  }
}
</style>

<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { recordingEditApi, type RecordingEditState, type ShowDetail } from '../../api';
import { setLength } from '../../episodeRow';
import { inSlot, SLOT_NAMES, type SlotReading } from '../../promotion';
import { LISTEN_URL } from '../dashboard/dashboard';
import RecordingPlayer from '../recording-editor/RecordingPlayer.vue';
import EpisodeIcon from './EpisodeIcon.vue';
import { airedSecs, type EpisodePhase } from './phase';
import type { RecordingPill } from './useEpisode';

// Another host's episode (flow rev 91, design proposal B): a page for
// listening under the heading box. The player plays the recording as it goes
// to SoundCloud (with the host's edit), then where the episode went. No step
// bar and no cards. Before and during the show (flow rev 110) the player's
// place reads "Not on air yet", or "On air now" with Listen live.

const props = defineProps<{
  show: ShowDetail;
  phase: EpisodePhase;
  recording: RecordingPill;
  announcements: SlotReading[];
  /** When the app plays it again ("None planned"); no row when the server cannot say. */
  reruns?: string | null;
}>();

const s = computed(() => props.show);

// The picked file, as the host's Recording card picks it.
const ownName = computed(() => s.value.recording_filename ?? null);
const picked = computed(() => s.value.recording_source ?? (ownName.value ? 'own' : 'show'));
const hasFile = computed(() =>
  picked.value === 'own' ? !!ownName.value : props.recording.state === 'ok'
);
const rawUrl = computed(() => {
  if (picked.value === 'own') return s.value.recording_url ?? null;
  return (
    s.value.latest_recording?.download_url ??
    (s.value.stream_mode === 'prerecorded' ? s.value.prerecorded_url : null) ??
    null
  );
});
const fileKey = computed(() =>
  hasFile.value
    ? `${picked.value}:${picked.value === 'own' ? ownName.value : (s.value.latest_recording?.id ?? '')}`
    : ''
);

// The host's applied edit: the player plays the edited file and shows its marks.
const editState = ref<RecordingEditState | null>(null);
const editedUrl = computed(() => s.value.edited_recording_url ?? null);
const edited = computed(() => s.value.recording_edit_status === 'done' && !!editedUrl.value);
// One source each: a reload of the episode with the same edit must not load it again.
watch(
  [fileKey, edited, () => s.value.recording_edited_at],
  async () => {
    editState.value = null;
    if (!fileKey.value || !edited.value) return;
    try {
      editState.value = await recordingEditApi.get(s.value.id);
    } catch {
      editState.value = null;
    }
  },
  { immediate: true }
);
const appliedEdit = computed(() => (edited.value ? (editState.value?.edit ?? null) : null));
// Until the edit loads, play nothing rather than the wrong file.
const src = computed(() =>
  edited.value ? (appliedEdit.value ? editedUrl.value : null) : rawUrl.value
);

const link = computed(() => s.value.soundcloud_url ?? null);
const isPublic = computed(() => !!link.value && !!s.value.soundcloud_public);

const onAir = computed(() => {
  const mode = s.value.stream_mode === 'prerecorded' ? 'Pre-recorded' : 'Live';
  const secs = airedSecs(s.value);
  return secs ? `${mode} · ${setLength(secs)}` : mode;
});
const soundcloud = computed(() =>
  isPublic.value ? 'Public track' : link.value ? 'Private track' : 'No track yet'
);
const instagram = computed(
  () =>
    (['pre', 'onair', 'post'] as const)
      .filter((slot) => inSlot(props.announcements, slot)?.state === 'sent')
      .map((slot) => SLOT_NAMES[slot])
      .join(' · ') || 'Nothing posted'
);
</script>

<template>
  <section v-if="show.on_air" data-tour="listen-player" class="listen" aria-label="On air">
    <p class="ep-lead">On air now</p>
    <a class="sc" :href="LISTEN_URL" target="_blank" rel="noopener"
      ><span>Listen live</span><EpisodeIcon name="external"
    /></a>
  </section>
  <section
    v-else-if="phase !== 'post'"
    data-tour="listen-player"
    class="listen"
    aria-label="On air"
  >
    <p class="ep-lead">Not on air yet · the recording plays here after the show.</p>
  </section>
  <section v-else data-tour="listen-player" class="listen" aria-label="Recording">
    <RecordingPlayer
      v-if="hasFile && fileKey"
      :show-id="show.id"
      :file-key="fileKey"
      title="Recording"
      :src="src"
      :edit="appliedEdit"
      :downloads="[]"
    />
    <p v-else class="ep-lead">{{ recording.text }}</p>
    <a v-if="isPublic" class="sc" :href="link ?? undefined" target="_blank" rel="noopener"
      ><span>Open on SoundCloud</span><EpisodeIcon name="external"
    /></a>
  </section>
  <dl data-tour="listen-went" class="went">
    <div>
      <dt>On air</dt>
      <dd>{{ onAir }}</dd>
    </div>
    <div v-if="reruns">
      <dt>Replays</dt>
      <dd>{{ reruns }}</dd>
    </div>
    <div>
      <dt>SoundCloud</dt>
      <dd>{{ soundcloud }}</dd>
    </div>
    <div>
      <dt>Instagram</dt>
      <dd>{{ instagram }}</dd>
    </div>
  </dl>
</template>

<style scoped>
.listen,
.went > div {
  border: 1px solid #2a2a42;
  border-radius: var(--radius-xl);
  background: var(--color-surface);
}

.listen {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 14px;
  padding: 18px;
}

.listen > :first-child {
  align-self: stretch;
}

.sc {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  min-height: 44px;
  padding: 0 16px;
  border: 1.5px solid var(--color-primary);
  border-radius: var(--radius-lg);
  color: var(--color-primary);
  font: 700 14px var(--font-family);
  letter-spacing: 0.05em;
  text-decoration: none;
}

.sc:hover {
  background: var(--color-primary);
  color: #000;
}

.went {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(200px, 1fr));
  gap: 16px;
  margin: 0;
}

.went > div {
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding: 16px 18px;
}

.went dt {
  font: 700 11px var(--font-ui);
  letter-spacing: 0.08em;
  text-transform: uppercase;
  color: #a8a8bc;
}

.went dd {
  margin: 0;
  overflow-wrap: anywhere;
  font-weight: 600;
  color: #fff;
}
</style>

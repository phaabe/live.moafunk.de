<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from 'vue';
import { BaseButton } from '@shared/components';
import {
  recordingEditApi,
  recordingPartsApi,
  showsApi,
  type RecordingEditState,
  type RecordingFile,
  type RecordingPartsState,
  type ShowDetail,
  type SoundCloudTrackPreview,
} from '../api';
import { postTime } from '../promotion';
import { span } from './recording-editor/edit';
import RecordingPlayer from './recording-editor/RecordingPlayer.vue';
import SnippetEditor from './recording-editor/SnippetEditor.vue';
import ShowRecordings, { isShort, recordedTimes } from './ShowRecordings.vue';
import EpisodeCard from './episode/EpisodeCard.vue';
import EpisodeIcon from './episode/EpisodeIcon.vue';
import ImageCropDialog from './ImageCropDialog.vue';
import type { EpisodePhase, Status, StepState } from './episode/phase';
import type { RecordingPill } from './episode/useEpisode';

// Recording & SoundCloud card of the episode page (step 4, the Recording tab).
// Design option C (#1082): three rows, one open at a time: File (two tabs, the
// show recording and an own file, each with its waveform; both can be edited;
// the show recording also lists its recorded parts; Continue opens SoundCloud), SoundCloud (the track,
// which file it has, private or public) and Instagram (the post-announcement
// waits for a public track; the snippets for it, flow `episode-recording-instagram`). A picked own file uploads at once and becomes the
// file for SoundCloud. Only an admin upload starts SoundCloud on its own. The
// post-announcement goes out at its booked time only while public. Other hosts
// see the status and a public track's link.

const props = defineProps<{
  show: ShowDetail;
  phase: EpisodePhase;
  /** Where the Publish recording step is. */
  state: StepState;
  /** Where the recording is after the show. */
  recording: RecordingPill;
  /** An admin turned SoundCloud off. */
  soundcloudOff?: boolean;
  /** Another host's episode: status and public links only. */
  readOnly?: boolean;
}>();
const emit = defineEmits<{ uploaded: []; changed: []; social: [] }>();

type Row = 'file' | 'soundcloud' | 'instagram';

const uploading = ref(false);
const progress = ref('');
const sending = ref(false);
const trackUrl = ref<string | null>(null);
const error = ref<string | null>(null);
const switching = ref(false);
const picking = ref(false);
/** Set after a switch here, until the parent reloads the show. */
const publicNow = ref<boolean | null>(null);
const fileInput = ref<HTMLInputElement | null>(null);
const editState = ref<RecordingEditState | null>(null);

const s = computed(() => props.show);
const post = computed(() => props.phase === 'post');
const prerecorded = computed(() => s.value.stream_mode === 'prerecorded');
const hasRecording = computed(
  () =>
    !!s.value.recording_filename ||
    !!s.value.recording_url ||
    s.value.latest_recording?.status === 'finalized'
);
const link = computed(() => trackUrl.value ?? s.value.soundcloud_url ?? null);
// A fresh upload is always private.
const isPublic = computed(
  () => publicNow.value ?? (!trackUrl.value && !!s.value.soundcloud_public)
);

// ---- The two files --------------------------------------------------------

const ownName = computed(() => s.value.recording_filename ?? null);
const picked = computed<RecordingFile>(
  () => s.value.recording_source ?? (ownName.value ? 'own' : 'show')
);
/** The show recording only counts after the show. */
const showRec = computed(() => (post.value ? props.recording.state : 'none'));
const hasFile = computed(() => (picked.value === 'own' ? !!ownName.value : showRec.value === 'ok'));
const rawUrl = computed(() => {
  if (picked.value === 'own') return s.value.recording_url ?? null;
  return (
    s.value.latest_recording?.download_url ??
    (prerecorded.value ? s.value.prerecorded_url : null) ??
    null
  );
});
const fileKey = computed(() =>
  hasFile.value && !props.readOnly
    ? `${picked.value}:${picked.value === 'own' ? ownName.value : (s.value.latest_recording?.id ?? '')}`
    : ''
);

// The edit of the picked file: its marks.
async function loadEdit() {
  editState.value = null;
  if (!fileKey.value) return;
  try {
    editState.value = await recordingEditApi.get(s.value.id);
  } catch {
    editState.value = null;
  }
}
// One source each: a reload of the episode with the same edit must not load it again.
watch([fileKey, () => s.value.recording_edit_status, () => s.value.recording_edited_at], loadEdit, {
  immediate: true,
});

const editedUrl = computed(() => s.value.edited_recording_url ?? null);
/** The applied edit: the player shows its marks and plays the edited file. */
const appliedEdit = computed(() =>
  s.value.recording_edit_status === 'done' && editedUrl.value
    ? (editState.value?.edit ?? null)
    : null
);
const playerTitle = computed(() => (picked.value === 'own' ? 'Own file' : 'Show recording'));
const downloads = computed(() => {
  const main = s.value.recording_download_url ?? editedUrl.value ?? rawUrl.value;
  const original =
    s.value.recording_original_download_url ?? (editedUrl.value ? rawUrl.value : null);
  return [
    ...(main ? [{ label: 'Download', url: main }] : []),
    ...(original && original !== main ? [{ label: 'Download original', url: original }] : []),
  ];
});

// ---- File tabs --------------------------------------------------------------

const TABS: { id: RecordingFile; label: string; icon: string }[] = [
  {
    id: 'show',
    label: 'Show recording',
    icon: 'M12 3a3 3 0 0 0-3 3v6a3 3 0 0 0 6 0V6a3 3 0 0 0-3-3zM19 11a7 7 0 0 1-14 0M12 18v3',
  },
  { id: 'own', label: 'Own file', icon: 'M12 16V4M7 9l5-5 5 5M5 20h14' },
];
/** The open tab is the picked file. Without a usable show recording it opens on Own file. */
const fileTab = ref<RecordingFile>(
  picked.value === 'show' && showRec.value === 'failed' && !ownName.value ? 'own' : picked.value
);
watch(picked, (file) => (fileTab.value = file));
const tabHasFile = computed(() =>
  fileTab.value === 'show' ? showRec.value === 'ok' : !!ownName.value
);
/** The waveform is the picked file's, so it shows on the picked tab only. */
const tabPlayer = computed(() => !!fileKey.value && picked.value === fileTab.value);
/** Until then the show recording may have to show as several recordings. */
const partsLoading = computed(
  () => fileTab.value === 'show' && wantsParts.value && !parts.value && !partsFailed.value
);
const recordingsShown = computed(() => fileTab.value === 'show' && hasRecordings.value);
/** When the show recording was made; the own file has no time. */
const playerTimes = computed(() => {
  const [part] = parts.value?.parts ?? [];
  return picked.value === 'show' && part ? recordedTimes(part) : undefined;
});
const tabId = (file: RecordingFile) => `${rowId('file')}-tab-${file}`;

/** A click on a tab picks its file once the file is there. */
let tabClicked = false;
async function openTab(file: RecordingFile) {
  tabClicked = true;
  fileTab.value = file;
  if (!tabHasFile.value || file === picked.value) return;
  if (!(await pick(file))) fileTab.value = picked.value;
}

// ---- The recordings of the show ------------------------------------------------

const parts = ref<RecordingPartsState | null>(null);
const partsFailed = ref(false);
const wantsParts = computed(() => post.value && !props.readOnly && !prerecorded.value);
/** The show has several recordings, or one that is not the show recording yet. */
const hasRecordings = computed(() => {
  const list = parts.value?.parts ?? [];
  return list.length > 1 || list.some((p) => !p.covered);
});
/** A recording is long enough to be used as the show recording. */
const usable = computed(() => !!parts.value?.parts.some((p) => !isShort(p)));
/** The host has to pick first: the server sends nothing to SoundCloud by itself. */
const waitsForPick = computed(() => hasRecordings.value && usable.value && !parts.value?.picked);
const rendering = computed(() => !!parts.value?.parts.some((p) => p.edit_status === 'rendering'));
async function loadParts() {
  if (!wantsParts.value) return;
  try {
    parts.value = await recordingPartsApi.get(s.value.id);
    partsFailed.value = false;
  } catch {
    partsFailed.value = true;
    return;
  }
  // No show recording, but its recordings are there: they are the next step.
  if (usable.value && showRec.value === 'failed' && !ownName.value && !tabClicked)
    fileTab.value = 'show';
}
watch(() => [s.value.id, showRec.value, s.value.latest_recording?.id], loadParts, {
  immediate: true,
});
/** The row the host works in stays open, and the poll below waits for the file. */
function joinStarted() {
  chosen.value = 'file';
  if (parts.value) parts.value = { ...parts.value, join: { status: 'joining', error: null } };
}
/** The full recording is the show recording now: SoundCloud is next. */
function recordingUsed() {
  chosen.value = 'soundcloud';
  void loadParts();
  emit('changed');
}

// While the server joins recordings or makes an edit, look again every 5 s.
let partsPoll: ReturnType<typeof setInterval> | undefined;
const joining = computed(() => parts.value?.join?.status === 'joining');
watch(
  () => joining.value || rendering.value,
  (busy) => {
    clearInterval(partsPoll);
    if (!busy) return;
    partsPoll = setInterval(loadParts, 5000);
    // The host comes back from Edit recording, or loads the page again: File
    // opens, and stays open when it is done.
    if (!chosen.value && picked.value === 'show') chosen.value = 'file';
  }
);
watch(joining, (now) => {
  if (!now && parts.value?.join?.status === 'ready') recordingUsed();
});
onBeforeUnmount(() => clearInterval(partsPoll));

/** Why the Show recording tab has no waveform. */
const showMessage = computed(() => {
  if (tabHasFile.value) return 'Loading the show recording…';
  if (!post.value)
    return s.value.on_air
      ? 'Recording now. The waveform shows up after the show.'
      : 'The recording starts when you go live.';
  if (showRec.value === 'processing')
    return 'Processing the recording. The waveform shows up when it is ready.';
  // Says why, e.g. "No usable recording · Shorter than 1 minute."
  const next = hasRecordings.value
    ? 'Use the recordings below, or upload your own file under Own file.'
    : 'Upload your own file under Own file.';
  return `${recordingLine.value.replace(/\.?$/, '.')} ${next}`;
});

const editNote = computed(() =>
  s.value.recording_edit_status === 'failed'
    ? 'Edit failed. Open Edit recording to try again.'
    : null
);

async function pick(file: RecordingFile): Promise<boolean> {
  if (file === picked.value) return true;
  if (picking.value) return false;
  picking.value = true;
  error.value = null;
  try {
    await recordingEditApi.setSource(s.value.id, file);
    emit('changed');
    return true;
  } catch (e) {
    error.value = e instanceof Error ? e.message : 'Could not pick the file';
    return false;
  } finally {
    picking.value = false;
  }
}

// ---- SoundCloud -----------------------------------------------------------

const serverTime = (v?: string | null) => (v ? Date.parse(v.replace(' ', 'T') + 'Z') : NaN);
/** SoundCloud has another file than the one that would go up now. */
const stale = computed(() => {
  if (!link.value || trackUrl.value) return false;
  if (s.value.soundcloud_current != null) return !s.value.soundcloud_current;
  // Tracks from before the file was stored: only an edit after the upload tells.
  return serverTime(s.value.soundcloud_uploaded_at) < serverTime(s.value.recording_edited_at);
});
const scFile = computed(() => {
  const src = s.value.soundcloud_source;
  if (!src || trackUrl.value) return null;
  const name = src === 'own' ? 'Own file' : 'Show recording';
  return s.value.soundcloud_edited ? `${name}, edited` : name;
});
const scFileLong = computed(() => {
  const sec = s.value.recording_edited_seconds;
  return scFile.value && s.value.soundcloud_edited && !stale.value && sec
    ? `${scFile.value} (${span(sec)})`
    : scFile.value;
});
const uploadedText = computed(() => {
  const at = s.value.soundcloud_uploaded_at;
  return at && !trackUrl.value ? postTime(at.replace(' ', 'T') + 'Z') : null;
});
const canSend = computed(() => !props.readOnly && hasFile.value);

async function sendToSoundCloud() {
  // The row the host works in stays open.
  chosen.value = 'soundcloud';
  sending.value = true;
  error.value = null;
  try {
    const result = await showsApi.uploadToSoundCloud(s.value.id);
    if (result.success && result.track_url) {
      trackUrl.value = result.track_url;
      publicNow.value = false;
      emit('changed');
    } else error.value = result.error || 'SoundCloud did not take the track';
  } catch (e) {
    const message = e instanceof Error ? e.message : 'Could not upload to SoundCloud';
    // Only an admin can connect the station's SoundCloud account.
    error.value = /not authorized/i.test(message)
      ? 'SoundCloud is not connected. An admin must connect the account again.'
      : message;
  } finally {
    sending.value = false;
  }
}

/** True when the track has that privacy now. */
async function setPublic(makePublic: boolean): Promise<boolean> {
  if (makePublic === isPublic.value) return true;
  chosen.value = 'soundcloud';
  switching.value = true;
  error.value = null;
  try {
    const result = await showsApi.setSoundCloudPrivacy(s.value.id, makePublic);
    if (!result.success) {
      error.value = result.error || 'SoundCloud did not change the track';
      return false;
    }
    publicNow.value = makePublic;
    // A private track has a secret link, so the link changes with the sharing.
    if (trackUrl.value && result.track_url) trackUrl.value = result.track_url;
    emit('changed');
    return true;
  } catch (e) {
    error.value = e instanceof Error ? e.message : 'Could not change the track on SoundCloud';
    return false;
  } finally {
    switching.value = false;
  }
}

// The track as SoundCloud has it (title, description), read when the row
// opens and again when the link changes (privacy, a new upload).
const track = ref<SoundCloudTrackPreview | null>(null);
const trackState = ref<'loading' | 'ok' | 'failed'>('loading');
let trackLoad = 0;
async function loadTrack() {
  const id = ++trackLoad;
  trackState.value = 'loading';
  try {
    const result = await showsApi.soundCloudTrack(s.value.id);
    if (id !== trackLoad) return;
    track.value = result;
    trackState.value = 'ok';
    // A new track opens in edit mode until the host saves it once.
    if (!result.saved && !editing.value && !props.readOnly) startEdit();
  } catch {
    if (id === trackLoad) trackState.value = 'failed';
  }
}

/** "Uploaded So 25.10. · 14:20 · Show recording, edited (1:47:40)" */
const scMeta = computed(() =>
  [uploadedText.value && `Uploaded ${uploadedText.value}`, scFileLong.value]
    .filter(Boolean)
    .join(' · ')
);

/** SoundCloud's tag list (`moafunk "deep house"`) as "#moafunk #deep house". */
const tagsLine = computed(() =>
  [...(track.value?.tag_list ?? '').matchAll(/"([^"]+)"|(\S+)/g)]
    .map((m) => `#${m[1] ?? m[2]}`)
    .join(' ')
);

// The track's details are read only; Edit makes them text fields, Save changes
// the track on SoundCloud and makes them read only again.
const editing = ref(false);
const draftTitle = ref('');
const draftGenre = ref('');
const draftTags = ref('');
const draftDescription = ref('');
const draftPublic = ref(false);
const savingText = ref(false);
/** The privacy the switch shows: the picked one in edit mode. */
const shownPublic = computed(() => (editing.value ? draftPublic.value : isPublic.value));
function startEdit() {
  draftTitle.value = track.value?.title ?? '';
  draftGenre.value = track.value?.genre ?? '';
  draftTags.value = track.value?.tag_list ?? '';
  draftDescription.value = track.value?.description ?? '';
  draftPublic.value = isPublic.value;
  setDraftArt(null);
  editing.value = true;
}
function cancelEdit() {
  setDraftArt(null);
  editing.value = false;
}

// A new cover for the SoundCloud track only (the episode image stays). It shows
// at once and goes to SoundCloud on Save.
const artInput = ref<HTMLInputElement | null>(null);
const cropDialog = ref<InstanceType<typeof ImageCropDialog> | null>(null);
const draftArt = ref<File | null>(null);
const draftArtUrl = ref<string | null>(null);
function setDraftArt(file: File | null) {
  if (draftArtUrl.value) URL.revokeObjectURL(draftArtUrl.value);
  draftArt.value = file;
  draftArtUrl.value = file ? URL.createObjectURL(file) : null;
}
async function pickArt(event: Event) {
  const input = event.target as HTMLInputElement;
  const file = input.files?.[0];
  input.value = '';
  if (!file) return;
  if (!['image/png', 'image/jpeg'].includes(file.type)) {
    error.value = 'The cover must be a PNG or JPEG.';
    return;
  }
  error.value = null;
  const picked = await cropDialog.value?.crop(file, 1);
  if (picked) setDraftArt(picked);
}
onBeforeUnmount(() => setDraftArt(null));
async function saveEdit() {
  // Without a loaded track only the privacy is editable.
  const t = track.value;
  const next = {
    title: draftTitle.value.trim(),
    genre: draftGenre.value.trim(),
    // "#house" is a tag "house" on SoundCloud.
    tag_list: draftTags.value.replace(/(^|\s|")#/g, '$1').trim(),
    description: draftDescription.value.trimEnd(),
  };
  const changed =
    t &&
    (!t.saved ||
      next.title !== (t.title ?? '') ||
      next.genre !== (t.genre ?? '') ||
      next.tag_list !== (t.tag_list ?? '') ||
      next.description !== (t.description ?? ''));
  if (t && changed) {
    savingText.value = true;
    error.value = null;
    try {
      await showsApi.setSoundCloudTrackDetails(s.value.id, next);
      track.value = { ...t, ...next, saved: true };
    } catch (e) {
      error.value = e instanceof Error ? e.message : 'Could not change the track on SoundCloud';
      return;
    } finally {
      savingText.value = false;
    }
  }
  if (draftArt.value) {
    savingText.value = true;
    error.value = null;
    try {
      const result = await showsApi.setSoundCloudArtwork(s.value.id, draftArt.value);
      if (track.value && result.artwork_url) {
        track.value = { ...track.value, artwork_url: result.artwork_url };
        setDraftArt(null);
      } else {
        // SoundCloud sent no new link: the picked picture stays as the preview.
        draftArt.value = null;
      }
    } catch (e) {
      error.value = e instanceof Error ? e.message : 'Could not change the cover on SoundCloud';
      return;
    } finally {
      savingText.value = false;
    }
  }
  if (await setPublic(draftPublic.value)) editing.value = false;
}

/** The track's cover: a picked new one, SoundCloud's, else the episode image. */
const art = computed(
  () =>
    draftArtUrl.value ??
    track.value?.artwork_url ??
    props.show.series_cover_url ??
    props.show.cover_url ??
    null
);
const artSrcset = computed(() =>
  draftArtUrl.value || track.value?.artwork_url
    ? undefined
    : ((props.show.series_cover_url ? props.show.series_cover_srcset : props.show.cover_srcset) ??
      undefined)
);

// ---- Instagram ------------------------------------------------------------

// ---- Rows -----------------------------------------------------------------

/** The row with the next step, until the host opens or closes one. */
const autoOpen = computed<Row | null>(() => {
  if (props.readOnly) return null;
  // After the show without a file, File says why (processing, no usable recording).
  if (!hasFile.value) return post.value ? 'file' : null;
  // Several recordings: the host picks in File before one goes up.
  if (waitsForPick.value && picked.value === 'show' && !link.value) return 'file';
  return link.value && isPublic.value ? 'instagram' : 'soundcloud';
});
const chosen = ref<Row | 'none' | null>(null);
const open = computed(() =>
  chosen.value === null ? autoOpen.value : chosen.value === 'none' ? null : chosen.value
);
function toggle(row: Row) {
  chosen.value = open.value === row ? 'none' : row;
}
const rowId = (row: Row) => `rec-${s.value.id}-${row}`;

watch(
  () => (open.value === 'soundcloud' && link.value ? `${s.value.id} ${link.value}` : null),
  (key) => {
    if (key) void loadTrack();
  },
  { immediate: true }
);

// ---- Status, upload ----------------------------------------------

// While the server makes the edited file, look again every 5 s.
let poll: ReturnType<typeof setInterval> | undefined;
watch(
  () => s.value.recording_edit_status === 'rendering',
  (rendering) => {
    clearInterval(poll);
    if (rendering) poll = setInterval(() => emit('changed'), 5000);
  },
  { immediate: true }
);
onBeforeUnmount(() => clearInterval(poll));

/** "Ready · 1:58:40", "Processing…", "No usable recording · …" */
const recordingLine = computed(() =>
  props.recording.text.replace(/^Recording (\w)/, (_, c: string) => c.toUpperCase())
);

const status = computed<Status>(() => {
  if (link.value) {
    return isPublic.value
      ? { tone: 'green', text: 'Public on SoundCloud' }
      : { tone: 'blue', text: 'Private on SoundCloud' };
  }
  if (post.value) {
    if (props.recording.state === 'ok' || hasRecording.value)
      return { tone: 'green', text: 'Recording ready' };
    if (props.recording.state === 'processing') return { tone: 'blue', text: 'Processing' };
    return { tone: 'red', text: 'No recording' };
  }
  if (prerecorded.value) {
    return s.value.prerecorded_filename
      ? { tone: 'green', text: 'Set ready' }
      : { tone: 'grey', text: 'No set yet' };
  }
  if (hasRecording.value) return { tone: 'green', text: 'File uploaded' };
  if (s.value.on_air) return { tone: 'red', text: 'Rec' };
  return { tone: 'grey', text: 'Not started' };
});

const lead = computed(() => {
  if (post.value) return '';
  if (prerecorded.value) return 'The uploaded set is the recording of this episode.';
  if (s.value.on_air)
    return 'The server records the show while it is on air. The recording ends when you end the episode.';
  return 'The recording starts when you go live. After the show it goes to SoundCloud as a private track.';
});

async function uploadFile(file: File) {
  if (uploading.value) return;
  // The file dialog only offers these; a dropped file can be anything.
  if (!/\.(mp3|wav)$/i.test(file.name)) {
    error.value = 'Only MP3 or WAV files.';
    return;
  }
  uploading.value = true;
  error.value = null;
  try {
    await showsApi.uploadRecording(s.value.id, file, (p) => {
      progress.value = p.phase === 'uploading' ? `Uploading… ${p.percent}%` : 'Uploading…';
    });
    emit('uploaded');
  } catch (e) {
    error.value = e instanceof Error ? e.message : 'Could not upload the recording';
  } finally {
    uploading.value = false;
    progress.value = '';
  }
}

async function upload(event: Event) {
  const input = event.target as HTMLInputElement;
  const file = input.files?.[0];
  if (file) await uploadFile(file);
  input.value = '';
}

const dragging = ref(false);
function drop(event: DragEvent) {
  dragging.value = false;
  const file = event.dataTransfer?.files?.[0];
  if (file) void uploadFile(file);
}
</script>

<template>
  <EpisodeCard title="Recording" :step="3" :state="state" :status="status" class="recording">
    <template #icon><EpisodeIcon name="cloud" /></template>

    <p v-if="lead" class="ep-lead">{{ lead }}</p>

    <!-- Another host's episode: the status and a public track's link. -->
    <dl v-if="readOnly" class="ep-kv">
      <div v-if="post">
        <dt>Recording</dt>
        <dd :class="{ ok: recording.state === 'ok', bad: recording.state === 'failed' }">
          {{ recordingLine }}
        </dd>
      </div>
      <div>
        <dt>SoundCloud</dt>
        <dd v-if="link && isPublic" class="wrap">
          Public track · <a :href="link" target="_blank" rel="noopener">Open on SoundCloud</a>
        </dd>
        <dd v-else-if="link">Private track</dd>
        <dd v-else class="mut">{{ post ? 'No track yet' : 'After the show' }}</dd>
      </div>
    </dl>

    <template v-else>
      <p v-if="soundcloudOff" class="notice">SoundCloud is temporarily not available.</p>
      <p v-if="error" class="field-error" role="alert">{{ error }}</p>
      <input
        ref="fileInput"
        type="file"
        class="rec-file"
        accept=".mp3,.wav,audio/mpeg,audio/wav"
        aria-label="Own file"
        :disabled="uploading"
        @change="upload"
      />

      <div class="rec-rows">
        <!-- File -->
        <div data-tour="rec-file" class="rec-row">
          <button
            type="button"
            class="rec-toggle"
            :aria-expanded="open === 'file'"
            :aria-controls="rowId('file')"
            @click="toggle('file')"
          >
            <svg
              class="rec-icon file"
              width="22"
              height="22"
              viewBox="0 0 24 24"
              aria-hidden="true"
            >
              <path d="M9 18V5l12-2v13" />
              <circle cx="6" cy="18" r="3" />
              <circle cx="18" cy="16" r="3" />
            </svg>
            <span class="rec-name">{{ 'File ' }}</span>
            <EpisodeIcon name="down" :size="18" class="rec-chev" />
          </button>
        </div>
        <div v-if="open === 'file'" :id="rowId('file')" class="rec-detail file">
          <div class="rec-tabs" role="tablist" aria-label="File for SoundCloud">
            <button
              v-for="t in TABS"
              :id="tabId(t.id)"
              :key="t.id"
              type="button"
              role="tab"
              :aria-selected="fileTab === t.id"
              :aria-controls="`${rowId('file')}-panel`"
              :class="{ on: fileTab === t.id }"
              :disabled="picking || uploading"
              @click="openTab(t.id)"
            >
              <svg
                width="16"
                height="16"
                viewBox="0 0 24 24"
                fill="none"
                stroke="currentColor"
                stroke-width="2.2"
                stroke-linecap="round"
                stroke-linejoin="round"
                aria-hidden="true"
              >
                <path :d="t.icon" />
              </svg>
              {{ t.label }}
            </button>
          </div>
          <div
            :id="`${rowId('file')}-panel`"
            class="rec-panel"
            role="tabpanel"
            :aria-labelledby="tabId(fileTab)"
          >
            <template v-if="parts && recordingsShown">
              <p v-if="showRec !== 'ok'" :class="['rec-why', { calm: showRec === 'processing' }]">
                {{ showMessage }}
              </p>
              <ShowRecordings
                :show-id="show.id"
                :state="parts"
                @joining="joinStarted"
                @used="recordingUsed"
              />
            </template>
            <RecordingPlayer
              v-else-if="tabPlayer && !partsLoading"
              card
              :show-id="show.id"
              :file-key="fileKey"
              :title="playerTitle"
              :times="playerTimes"
              :src="appliedEdit ? editedUrl : rawUrl"
              :edit="appliedEdit"
              :downloads="downloads"
              :edit-to="`/shows/${show.id}/edit-recording`"
            />
            <div v-else-if="fileTab === 'show'" class="rec-msg">
              <p :class="{ warn: showRec === 'failed' }">{{ showMessage }}</p>
              <span
                v-if="showRec === 'processing' || tabHasFile"
                class="rec-busy"
                aria-hidden="true"
                ><span></span
              ></span>
            </div>
            <div v-else-if="ownName" class="rec-msg">
              <p>{{ `Loading ${ownName}…` }}</p>
              <span class="rec-busy" aria-hidden="true"><span></span></span>
            </div>
            <template v-else>
              <p v-if="showRec === 'failed'" class="rec-why">
                {{ recordingLine.replace(/\.?$/, '.') }}
              </p>
              <!-- The whole field opens the file dialog; Choose file is its keyboard way in. -->
              <div
                :class="['rec-drop', { over: dragging }]"
                @dragover.prevent="dragging = true"
                @dragleave="dragging = false"
                @drop.prevent="drop"
                @click="fileInput?.click()"
              >
                <p>{{ uploading ? progress || 'Uploading…' : 'Drop an MP3 or WAV here' }}</p>
                <span v-if="uploading" class="rec-busy" aria-hidden="true"><span></span></span>
                <BaseButton v-else variant="secondary">Choose file</BaseButton>
                <p class="rec-help">A finished mix from you. It uploads to our storage first.</p>
              </div>
            </template>
            <p v-if="tabPlayer && !recordingsShown && editNote" class="rec-help bad">
              {{ editNote }}
            </p>
            <p v-if="fileTab === 'show' && partsFailed && !hasRecordings" class="rec-help bad">
              The recordings of the show could not be loaded.
            </p>
          </div>
          <div v-if="!recordingsShown" class="rec-foot">
            <BaseButton
              v-if="fileTab === 'own' && ownName"
              variant="secondary"
              :loading="uploading"
              @click="fileInput?.click()"
              >Replace file</BaseButton
            >
            <BaseButton :disabled="!tabPlayer" @click="chosen = 'soundcloud'"
              >Use this recording</BaseButton
            >
          </div>
        </div>

        <!-- SoundCloud -->
        <div data-tour="rec-soundcloud" class="rec-row">
          <button
            type="button"
            class="rec-toggle"
            :aria-expanded="open === 'soundcloud'"
            :aria-controls="rowId('soundcloud')"
            @click="toggle('soundcloud')"
          >
            <svg class="rec-icon sc" width="24" height="22" viewBox="0 0 26 24" aria-hidden="true">
              <path d="M3 14v3M6.5 11v6M10 9v8M13.5 7.5V17" />
              <path d="M16.5 8a5 5 0 0 1 5 4.6 2.6 2.6 0 0 1-1 4.4h-3.5" />
            </svg>
            <span class="rec-name">{{ 'SoundCloud ' }}</span>
            <EpisodeIcon name="down" :size="18" class="rec-chev" />
          </button>
          <BaseButton
            v-if="!link && canSend"
            variant="secondary"
            class="rec-row-action"
            :disabled="soundcloudOff"
            :loading="sending"
            @click="sendToSoundCloud"
            >Upload to SoundCloud</BaseButton
          >
        </div>
        <div v-if="open === 'soundcloud'" :id="rowId('soundcloud')" class="rec-detail sc">
          <!-- One column: the track as it is on SoundCloud, its cover on top. -->
          <div v-if="link" class="sc-col">
            <p class="sc-meta">
              <span>{{ scMeta }}</span>
              <template v-if="stale">
                <span class="sc-warn">Older file</span>
                <button
                  type="button"
                  class="sc-small"
                  :disabled="sending || switching || editing || soundcloudOff"
                  @click="sendToSoundCloud"
                >
                  {{ sending ? 'Uploading…' : 'Re-upload' }}
                </button>
              </template>
            </p>
            <div class="sc-art">
              <img
                v-if="art"
                class="sc-cover"
                :src="art"
                :srcset="artSrcset"
                sizes="200px"
                alt="Track cover"
              />
              <span v-else class="sc-cover none" aria-hidden="true">
                <EpisodeIcon name="cloud" :size="40" />
              </span>
              <template v-if="editing">
                <button
                  type="button"
                  class="sc-small sc-replace"
                  :disabled="savingText || switching"
                  @click="artInput?.click()"
                >
                  Replace image
                </button>
                <input
                  ref="artInput"
                  type="file"
                  class="rec-file"
                  accept="image/png,image/jpeg"
                  aria-label="Track cover"
                  @change="pickArt"
                />
              </template>
            </div>
            <template v-if="!editing">
              <p v-if="trackState !== 'ok' || !track" class="sc-note">
                {{ trackState === 'loading' ? 'Loading the track…' : 'No preview right now.' }}
              </p>
              <dl v-else class="sc-fields">
                <div>
                  <dt>Title</dt>
                  <dd>{{ track.title || 'None' }}</dd>
                </div>
                <div>
                  <dt>Genre</dt>
                  <dd :class="{ none: !track.genre }">{{ track.genre || 'None' }}</dd>
                </div>
                <div>
                  <dt>Additional tags</dt>
                  <dd :class="{ none: !tagsLine }">{{ tagsLine || 'None' }}</dd>
                </div>
                <div>
                  <dt>Description</dt>
                  <dd :class="['sc-desc', { none: !track.description }]">
                    {{ track.description || 'None' }}
                  </dd>
                </div>
              </dl>
            </template>
            <template v-else-if="track">
              <label class="sc-field">
                <span class="label">Title</span>
                <input
                  v-model="draftTitle"
                  class="sc-input"
                  type="text"
                  required
                  :disabled="savingText || switching"
                />
              </label>
              <label class="sc-field">
                <span class="label">Genre</span>
                <input
                  v-model="draftGenre"
                  class="sc-input"
                  type="text"
                  :disabled="savingText || switching"
                />
              </label>
              <label class="sc-field">
                <span class="label">Additional tags</span>
                <input
                  v-model="draftTags"
                  class="sc-input"
                  type="text"
                  :disabled="savingText || switching"
                />
                <span class="sc-hint"
                  >Separate tags with spaces. Put a tag with spaces in quotes.</span
                >
              </label>
              <label class="sc-field">
                <span class="label">Description</span>
                <textarea
                  v-model="draftDescription"
                  class="sc-input"
                  rows="6"
                  :disabled="savingText || switching"
                ></textarea>
              </label>
            </template>
            <!-- The same small switch read only and in edit mode; only edit mode can click it. -->
            <div class="sc-field">
              <span :id="`${rowId('soundcloud')}-privacy`" class="sc-sub">Privacy</span>
              <span
                class="sc-priv"
                role="group"
                :aria-labelledby="`${rowId('soundcloud')}-privacy`"
              >
                <button
                  type="button"
                  :class="['priv', { on: !shownPublic }]"
                  :aria-pressed="!shownPublic"
                  :disabled="!editing || savingText || switching"
                  @click="draftPublic = false"
                >
                  Private
                </button>
                <button
                  type="button"
                  :class="['pub', { on: shownPublic }]"
                  :aria-pressed="shownPublic"
                  :disabled="!editing || savingText || switching"
                  @click="draftPublic = true"
                >
                  Public
                </button>
              </span>
            </div>
            <div v-if="!editing" class="sc-acts">
              <button
                type="button"
                class="sc-small"
                :disabled="sending || soundcloudOff"
                @click="startEdit"
              >
                Edit
              </button>
              <a :href="link" target="_blank" rel="noopener" class="sc-link">Open on SoundCloud</a>
            </div>
            <p v-if="stale" class="rec-help warn">
              Re-upload makes a new private track and deletes the old one.
            </p>
            <p class="rec-help">
              {{
                shownPublic
                  ? 'Everyone can listen. The post-announcement goes out at its time.'
                  : 'Only people with the secret link can listen.'
              }}
            </p>
            <ImageCropDialog ref="cropDialog" title="Crop cover" />
          </div>
          <p v-else class="rec-help">
            {{
              canSend
                ? 'The picked file goes up as a private track. You make it public when you are ready.'
                : 'Upload works once there is a file.'
            }}
          </p>
          <div class="rec-foot">
            <span v-if="editing" class="sc-save">
              <BaseButton variant="ghost" :disabled="savingText || switching" @click="cancelEdit"
                >Cancel</BaseButton
              >
              <BaseButton
                :loading="savingText || switching"
                :disabled="soundcloudOff || (!!track && !draftTitle.trim())"
                @click="saveEdit"
                >Save</BaseButton
              >
            </span>
            <BaseButton v-else variant="secondary" :disabled="!link" @click="chosen = 'instagram'"
              >Continue</BaseButton
            >
          </div>
        </div>

        <!-- Instagram -->
        <div data-tour="rec-instagram" class="rec-row">
          <button
            type="button"
            class="rec-toggle"
            :aria-expanded="open === 'instagram'"
            :aria-controls="rowId('instagram')"
            @click="toggle('instagram')"
          >
            <svg class="rec-icon ig" width="22" height="22" viewBox="0 0 24 24" aria-hidden="true">
              <rect x="3" y="3" width="18" height="18" rx="5" />
              <circle cx="12" cy="12" r="4" />
            </svg>
            <span class="rec-name">{{ 'Instagram ' }}</span>
            <EpisodeIcon name="down" :size="18" class="rec-chev" />
          </button>
        </div>
        <div v-if="open === 'instagram'" :id="rowId('instagram')" class="rec-detail">
          <p class="notice info">
            <svg
              class="info-icon"
              width="18"
              height="18"
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              stroke-width="2"
              stroke-linecap="round"
              aria-hidden="true"
            >
              <circle cx="12" cy="12" r="9" />
              <path d="M12 11v6M12 7.5v.5" />
            </svg>
            <span
              >Up to 3 snippets of 5–30 s. They go into the post as video slides after the
              image.</span
            >
          </p>
          <SnippetEditor v-if="fileKey" :key="fileKey" :show-id="show.id" />
          <p v-else class="rec-help">Snippets can be placed once the recording is ready.</p>
          <BaseButton variant="ghost" @click="emit('social')">Go to Instagram</BaseButton>
        </div>
      </div>
    </template>
  </EpisodeCard>
</template>

<style scoped>
.notice {
  margin: 0;
  padding: 12px 14px;
  border: 1px solid #6b5a1e;
  border-radius: var(--radius-lg);
  color: #f3d77a;
}

.notice.info {
  display: flex;
  align-items: flex-start;
  gap: 10px;
  max-width: 640px;
  padding: 10px 14px;
  border-color: rgba(96, 165, 250, 0.45);
  background: rgba(96, 165, 250, 0.08);
  color: #c7ddfb;
  font-size: 14px;
  line-height: 1.45;
}

.info-icon {
  flex: none;
  margin-top: 1px;
  color: #60a5fa;
}

.wrap {
  overflow-wrap: anywhere;
}

.rec-file {
  position: absolute;
  width: 1px;
  height: 1px;
  overflow: hidden;
  clip-path: inset(50%);
  white-space: nowrap;
}

.rec-msg {
  display: flex;
  flex-direction: column;
  justify-content: center;
  gap: 12px;
  min-height: 120px;
  padding: 14px;
  border: 1px solid #2a2a42;
  border-radius: 10px;
  background: #06060f;
}

.rec-msg p {
  margin: 0;
  font-size: 15px;
  line-height: 1.5;
  color: #e4e4ee;
}

.rec-msg p.warn {
  color: #fcd34d;
}

.rec-busy {
  display: block;
  max-width: 420px;
  height: 6px;
  border-radius: 3px;
  background: #2a2a42;
  overflow: hidden;
}

.rec-busy span {
  display: block;
  width: 30%;
  height: 100%;
  background: #fbbf24;
  animation: rec-slide 1.4s linear infinite;
}

@keyframes rec-slide {
  from {
    transform: translateX(-100%);
  }
  to {
    transform: translateX(340%);
  }
}

.rec-rows {
  border-bottom: 1px solid #2a2a42;
}

.rec-row {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px 12px;
  padding: 4px 0;
  border-top: 1px solid #2a2a42;
}

.rec-toggle {
  flex: 1 1 320px;
  min-width: 0;
  display: flex;
  align-items: center;
  gap: 14px;
  min-height: 60px;
  padding: 8px 10px;
  border: 0;
  border-radius: var(--radius-lg);
  background: transparent;
  color: var(--color-text);
  font: inherit;
  text-align: left;
  cursor: pointer;
}

.rec-toggle:hover {
  background: #151530;
}

.rec-toggle:focus-visible,
.sc-priv button:focus-visible {
  outline: 2px solid var(--color-primary);
  outline-offset: 2px;
}

.rec-icon {
  flex: none;
  fill: none;
  stroke-width: 2;
  stroke-linecap: round;
  stroke-linejoin: round;
}

.rec-icon.file {
  stroke: var(--color-primary);
}

.rec-icon.sc {
  stroke: #ff8a3d;
}

.rec-icon.ig {
  stroke: #f472b6;
}

.rec-name {
  flex: 1;
  font: 700 11px var(--font-family);
  letter-spacing: 0.08em;
  text-transform: uppercase;
  color: #ddd;
}

.rec-vis {
  display: inline-flex;
  margin-right: 2px;
  padding: 2px 8px;
  border-radius: 999px;
  font: 700 11px var(--font-family);
  letter-spacing: 0.08em;
  text-transform: uppercase;
}

.rec-vis.priv {
  background: #3b2410;
  color: #fb923c;
}

.rec-vis.pub {
  background: #183b18;
  color: #4ade80;
}

.rec-chev {
  flex: none;
  color: #a8a8bc;
  transition: transform 0.15s;
}

.rec-toggle[aria-expanded='true'] .rec-chev {
  transform: rotate(180deg);
}

.rec-row-action {
  margin-right: 10px;
}

.rec-detail {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 12px;
  padding: 4px 10px 20px 58px;
}

.rec-help {
  margin: 0;
  max-width: 640px;
  font-size: 13px;
  line-height: 1.5;
  color: #a8a8bc;
}

.rec-help.bad {
  color: #f87171;
}

/* File: tabs, then the tab's waveform or drop field, then its buttons with Use this recording on the right. */
.rec-detail.file {
  align-items: stretch;
}

.rec-tabs {
  display: inline-flex;
  align-self: flex-end;
  gap: 4px;
  padding: 4px;
  border: 1px solid #2c2c46;
  border-radius: 12px;
  background: #16162c;
}

.rec-tabs button {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  min-height: 40px;
  padding: 0 14px;
  border: 0;
  border-radius: 9px;
  background: transparent;
  color: #a3a3ba;
  font: 600 14px var(--font-ui);
  cursor: pointer;
}

.rec-tabs button:not(.on, :disabled):hover {
  color: #fff;
}

.rec-tabs button.on {
  background: rgba(255, 236, 68, 0.14);
  color: #ffec44;
}

.rec-tabs button:disabled {
  cursor: default;
}

.rec-tabs button:focus-visible {
  outline: 2px solid var(--color-primary);
  outline-offset: 2px;
}

.rec-panel {
  display: flex;
  flex-direction: column;
  gap: 12px;
}

.rec-why {
  margin: 0;
  font-size: 15px;
  color: #fcd34d;
}

.rec-why.calm {
  color: #e4e4ee;
}

.rec-drop {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 12px;
  min-height: 160px;
  padding: 20px;
  border: 2px dashed #34344c;
  border-radius: 10px;
  background: #06060f;
  text-align: center;
  cursor: pointer;
}

.rec-drop:hover,
.rec-drop.over {
  border-color: var(--color-primary);
}

.rec-drop.over {
  background: #151530;
}

/* Moving over a child would fire dragleave on the field. */
.rec-drop.over > * {
  pointer-events: none;
}

.rec-drop > p:first-child {
  margin: 0;
  font-size: 15px;
  font-weight: 600;
  color: #e4e4ee;
}

.rec-drop .rec-busy {
  width: 100%;
}

.rec-foot {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
}

.rec-foot > :last-child {
  margin-left: auto;
}

/* Privacy: a small, light switch; the picked side tinted orange or green. */
.sc-priv {
  display: inline-flex;
  align-self: flex-start;
  padding: 2px;
  border: 1px solid #34344c;
  border-radius: 999px;
}

.sc-priv button {
  min-height: 28px;
  padding: 0 12px;
  border: 0;
  border-radius: 999px;
  background: transparent;
  color: #8a8aa3;
  font: 600 13px var(--font-ui);
  cursor: pointer;
}

.sc-priv button.priv.on {
  background: #3b2410;
  color: #fb923c;
}

.sc-priv button.pub.on {
  background: #183b18;
  color: #4ade80;
}

/* Read only it shows the privacy, it cannot be clicked. */
.sc-priv button:disabled {
  cursor: default;
}

.sc-priv button:hover:not(:disabled):not(.on) {
  color: #e4e4ee;
}

.rec-detail.sc {
  align-items: stretch;
}

.sc-col {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 12px;
  max-width: 640px;
}

/* Uploaded and file: small and grey, at the top. */
.sc-meta {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 4px 10px;
  margin: 0;
  font-size: 12px;
  color: #8a8aa3;
}

/* Read only: each value under a small heading, like the fields of edit mode. */
.sc-fields {
  display: flex;
  flex-direction: column;
  gap: 14px;
  margin: 0;
}

.sc-fields > div {
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.sc-fields dt,
.sc-field .label,
.sc-sub {
  font-size: var(--font-size-sm);
  color: var(--color-text-muted);
}

.sc-fields dd {
  margin: 0;
  font-size: 15px;
  color: #fff;
  overflow-wrap: anywhere;
}

.sc-fields dd.none {
  color: #6f6f88;
}

/* The description keeps its line breaks. */
.sc-fields dd.sc-desc {
  line-height: 1.5;
  white-space: pre-line;
}

.sc-hint {
  font-size: 12px;
  color: #8a8aa3;
}

.sc-note {
  margin: 0;
  font-size: 14px;
  color: #a8a8bc;
}

.sc-acts {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px 14px;
}

.sc-link {
  color: var(--color-primary);
  font-size: 14px;
}

.sc-link:hover {
  color: #fff;
}

.sc-link:focus-visible {
  outline: 2px solid var(--color-primary);
  outline-offset: 2px;
}

.sc-field {
  display: flex;
  flex-direction: column;
  gap: 6px;
  align-self: stretch;
}

.sc-input {
  width: 100%;
  min-height: 44px;
  padding: var(--spacing-sm) var(--spacing-md);
  border: 1px solid #34344c;
  border-radius: var(--radius-lg);
  background: #06060f;
  color: var(--color-text);
  font: 15px var(--font-ui);
}

textarea.sc-input {
  resize: vertical;
  line-height: 1.4;
}

.sc-art {
  position: relative;
}

.sc-cover {
  display: block;
  width: 200px;
  aspect-ratio: 1;
  border-radius: 10px;
  object-fit: cover;
}

/* Replace image sits on the cover, like on soundcloud.com. */
.sc-replace {
  position: absolute;
  bottom: 10px;
  left: 10px;
  background: rgb(0 0 0 / 75%);
  color: #fff;
}

.sc-save {
  display: flex;
  gap: 10px;
}

.sc-cover.none {
  display: flex;
  align-items: center;
  justify-content: center;
  background: #151530;
  color: #ff8a3d;
}

.sc-warn {
  font-size: 13px;
  font-weight: 600;
  color: #fcd34d;
}

/* Re-upload and Edit: small, next to what they act on. */
.sc-small {
  min-height: 28px;
  padding: 0 10px;
  border: 1px solid #34344c;
  border-radius: 6px;
  background: transparent;
  color: #e4e4ee;
  font: 700 11px var(--font-family);
  letter-spacing: 0.08em;
  text-transform: uppercase;
  cursor: pointer;
}

.sc-small:hover:not(:disabled) {
  border-color: var(--color-primary);
  color: #fff;
}

.sc-small:disabled {
  opacity: 0.4;
  cursor: default;
}

.sc-small:focus-visible {
  outline: 2px solid var(--color-primary);
  outline-offset: 2px;
}

.rec-help.warn {
  color: #fcd34d;
}

@media (max-width: 640px) {
  .rec-detail {
    padding-left: 10px;
  }

  /* The waveforms need the width. */
  .rec-detail.file {
    padding-right: 0;
    padding-left: 0;
  }

  .rec-tabs {
    align-self: stretch;
  }

  .rec-tabs > * {
    flex: 1;
    justify-content: center;
    padding: 0 8px;
    white-space: nowrap;
  }
}
</style>

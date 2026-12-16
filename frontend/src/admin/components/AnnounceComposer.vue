<script setup lang="ts">
import { computed, onUnmounted, ref, watch } from 'vue';
import { BaseButton, BaseModal } from '@shared/components';
import {
  announcementsApi,
  seriesApi,
  showsApi,
  type Announcement,
  type AnnouncementImage,
  type AnnouncementSlot,
  type AnnouncementTime,
  type ShowDetail,
  type TelegramOnAir,
  telegramOnAirApi,
} from '../api';
import BoardIcon from './BoardIcon.vue';
import BookTime from './BookTime.vue';
import EpisodeIcon from './episode/EpisodeIcon.vue';
import ImageCropDialog from './ImageCropDialog.vue';
import type { Snippet } from './recording-editor/edit';
import SnippetEditor from './recording-editor/SnippetEditor.vue';
import {
  CAPTION_MAX,
  cleanHandle,
  COLLABORATORS_MAX,
  editable,
  EPISODE_LIMIT,
  handleError,
  HEADLINE_MAX,
  inSlot,
  INSTAGRAM_OFF_NOTE,
  PAUSED_NOTE,
  PHOTO_MAX_MB,
  photoError as checkPhoto,
  postTime,
  SLOT_NAMES,
  TAGS_MAX,
  untilText,
} from '../promotion';

// The post widget of one announcement slot (#1052): photo, text, people,
// time and a live preview. The episode page shows it in a popup; the flow
// screen `announce` (/shows/<id>/announce/<pre|post>) shows it as a page.
// The on-air story has no text and no people: it goes out at go-live, with the
// Telegram message to the Moafunk channel (#1056) set up next to it. The
// pre-announcement is a story too (flow rev 109): a headline and a booked
// time, but no caption and no people.

const props = defineProps<{ showId: number; slot: AnnouncementSlot }>();
const emit = defineEmits<{ done: []; cancel: [] }>();

const show = ref<ShowDetail | null>(null);
const list = ref<Announcement[]>([]);
const times = ref<AnnouncementTime[]>([]);
const error = ref<string | null>(null);
const saving = ref(false);
/** Until load() is done its values would overwrite what the host typed. */
const loading = ref(true);
const paused = ref(false);
const instagramOff = ref(false);
const needsApproval = ref(false);
/** "Post now" is offered (staging always; production when no time is left before the show). */
const postNow = ref(false);
/** The Book a time popup is open. */
const picking = ref(false);

const image = ref<AnnouncementImage>('cover');
/** The uploaded photo; only used with `image === 'upload'`. */
const imageKey = ref<string | null>(null);
const uploading = ref(false);
const photoError = ref<string | null>(null);
const headline = ref('');
const caption = ref('');
/** Collaborator accounts; a new post starts with the Show's Instagram handles. */
const extras = ref<string[]>([]);
const tags = ref<string[]>([]);
const extraDraft = ref('');
const tagDraft = ref('');
const extraError = ref<string | null>(null);
const tagError = ref<string | null>(null);
const when = ref('');
const layout = ref<'band' | 'split'>('band');
/** `when` value of the "Post now" choice (pre slot only). */
const NOW = 'now';
const cropDialog = ref<InstanceType<typeof ImageCropDialog> | null>(null);

/** The post-announcement is a feed post with text and people; the stories have neither. */
const feed = computed(() => props.slot === 'post');
/** Pre and post have a headline and a booked time; the on-air story goes out at go-live. */
const booked = computed(() => props.slot !== 'onair');

/** Telegram's caption limit: the message goes out with the episode cover. */
const TG_MAX = 1024;
/** The on-air slot also holds the Telegram message; empty means none. */
const withTelegram = computed(() => props.slot === 'onair');
const tg = ref<TelegramOnAir | null>(null);
const tgText = ref('');
/** Bot, channel and the admin switch are on (announcements meta). */
const telegramOn = ref(false);
const tgSent = computed(() => tg.value?.state === 'sent');
const tgError = computed(() =>
  tgText.value.length > TG_MAX ? `Telegram: max ${TG_MAX} characters.` : null
);
/** Save writes the Telegram message: new text, or an empty field cancels a set-up one. */
const tgPart = computed(
  () =>
    withTelegram.value &&
    telegramOn.value &&
    !tgSent.value &&
    (tgText.value.trim() !== '' || ['scheduled', 'failed'].includes(tg.value?.state ?? ''))
);
/**
 * Shape (width / height) of the photo in the image the server draws
 * (announcement_image.rs): pre band 1080×1920, pre split 1080×1152, on-air
 * square, post 936×693. The server center-crops the rest.
 */
const photoAspect = computed(() => {
  if (props.slot === 'onair') return 1;
  if (props.slot === 'pre') return layout.value === 'band' ? 9 / 16 : 15 / 16;
  return 4 / 3;
});
const current = computed(() => inSlot(list.value, props.slot));
/** After it is sent the caption is frozen. */
const sent = computed(() => current.value?.state === 'sent');
const used = computed(
  () => list.value.filter((a) => a.state !== 'cancelled' && a.slot !== props.slot).length + 1
);
/** The When row: the booked time, "Now", or nothing booked yet. */
const whenAt = computed(() =>
  when.value === NOW ? 'Now' : when.value ? postTime(when.value) : ''
);
const whenRel = computed(() => (when.value && when.value !== NOW ? untilText(when.value) : ''));
const collaborators = computed(() => extras.value.length);

const headlineError = computed(() =>
  headline.value.length > HEADLINE_MAX ? `Headline: max ${HEADLINE_MAX} characters.` : null
);
const captionError = computed(() =>
  caption.value.length > CAPTION_MAX ? `Caption: max ${CAPTION_MAX} characters.` : null
);
/** The post slot may be saved without a time: it waits until the host books one. */
const needsTime = computed(() => props.slot === 'pre');
const valid = computed(
  () =>
    (!booked.value || (!headlineError.value && headline.value.trim() !== '')) &&
    (!feed.value || (!captionError.value && caption.value.trim() !== '')) &&
    (image.value !== 'upload' || !!imageKey.value) &&
    !tgError.value &&
    !uploading.value &&
    !loading.value &&
    (!needsTime.value || when.value !== '')
);
/** Also for a post that waits for an admin: the approval shows only as its status (flow rev 69). */
const action = computed(() => (feed.value ? 'Schedule post' : 'Schedule story'));
/** When the post goes out, in one line. */
const whenLine = computed(() => {
  if (props.slot === 'onair')
    return 'Goes out when you go live. A pre-recorded show sends it when its file starts playing.';
  if (when.value === NOW)
    return 'Post now sends it within a minute. The station limits per day and week still apply, and a new host’s post still waits for an admin.';
  if (!when.value) return 'No time booked yet: it waits until you book one.';
  const at = `Goes out ${postTime(when.value)}.`;
  return props.slot === 'post'
    ? `${at} Only if the SoundCloud track is public by then, else the time is unset.`
    : at;
});

/** Post slot: the snippets of the picked recording file go out as video slides. */
const snippets = ref<Snippet[]>([]);

async function load() {
  error.value = null;
  loading.value = true;
  try {
    const [loaded, announcements, offered, meta, telegram] = await Promise.all([
      showsApi.get(props.showId),
      announcementsApi.list(props.showId),
      booked.value ? announcementsApi.times(props.showId, props.slot) : [],
      announcementsApi.meta(props.showId),
      withTelegram.value ? telegramOnAirApi.get(props.showId) : null,
    ]);
    show.value = loaded;
    tg.value = telegram;
    tgText.value = telegram && telegram.state !== 'cancelled' ? telegram.text : '';
    telegramOn.value = !!meta.telegram;
    paused.value = meta.paused;
    instagramOff.value = !meta.services.instagram;
    needsApproval.value = meta.needs_approval;
    postNow.value = !!meta.post_now;
    list.value = announcements;
    times.value = offered;
    const series = loaded.series_slug ? await seriesApi.get(loaded.series_slug) : null;
    const showHandles = series?.instagram_handles ?? [];

    const a = current.value;
    image.value = a?.image_source ?? 'cover';
    imageKey.value = a?.image_key ?? null;
    headline.value = a?.headline ?? '';
    // The caption draft comes from the episode description.
    caption.value = a?.caption ?? loaded.description ?? '';
    // A post saved with the old "Invite @show" check gets that account in front.
    const people = a
      ? [...(a.collaborator && showHandles[0] ? [showHandles[0]] : []), ...a.extra_collaborators]
      : showHandles;
    extras.value = [...new Set(people.map((h) => h.toLowerCase()))].slice(0, COLLABORATORS_MAX);
    tags.value = [...(a?.user_tags ?? [])];
    layout.value = a?.layout ?? 'band';
    const free = offered.filter((t) => t.free);
    // The booked time stays; a new pre-announcement gets the suggested one.
    // A post-announcement may wait without a time until the host books one.
    when.value = a?.send_now
      ? NOW
      : (a?.scheduled_at ??
        (props.slot === 'pre' ? (free.find((t) => t.default) ?? free[0])?.scheduled_at : '') ??
        '');
  } catch (e) {
    error.value = e instanceof Error ? e.message : 'Could not load the announcement';
  } finally {
    loading.value = false;
  }
}

watch(() => [props.showId, props.slot], load, { immediate: true });

// The preview is rendered by the backend; wait until the typing stops.
const preview = ref('');
let previewTimer: ReturnType<typeof setTimeout> | null = null;
watch(
  [headline, layout, image, imageKey, () => props.showId, () => props.slot],
  () => {
    if (previewTimer) clearTimeout(previewTimer);
    previewTimer = setTimeout(() => {
      preview.value = announcementsApi.previewUrl(
        props.showId,
        props.slot,
        headline.value,
        layout.value,
        image.value,
        image.value === 'upload' ? imageKey.value : null
      );
    }, 400);
  },
  { immediate: true }
);
onUnmounted(() => {
  if (previewTimer) clearTimeout(previewTimer);
});
const previewAlt = computed(() => {
  if (!feed.value) return 'Preview · 9:16 story by moafunk_radio';
  const names = extras.value.join(' and ');
  return `Preview · 4:5 post by moafunk_radio${names ? ` and ${names}` : ''}`;
});

/** Check the picked photo, then upload it at once. */
async function pickPhoto(event: Event) {
  const input = event.target as HTMLInputElement;
  const file = input.files?.[0];
  if (!file) return;
  photoError.value = checkPhoto(file);
  // A photo of another shape opens "Crop photo" first; Cancel uploads nothing.
  const picked = photoError.value ? null : await cropDialog.value?.crop(file, photoAspect.value);
  // A cropped PNG can be bigger than the picked file.
  if (picked) photoError.value = checkPhoto(picked);
  if (!picked || photoError.value) {
    input.value = '';
    return;
  }
  uploading.value = true;
  try {
    imageKey.value = (await announcementsApi.upload(props.showId, picked)).image_key;
  } catch (e) {
    photoError.value = e instanceof Error ? e.message : 'Could not upload the photo';
    input.value = '';
  } finally {
    uploading.value = false;
  }
}

/** Add a typed handle to a list; null when it was added (or already there). */
function addHandle(draft: string, into: string[], others: string[]): string | null {
  const h = cleanHandle(draft).toLowerCase();
  if (!h) return null;
  const wrong = handleError(h);
  if (wrong) return wrong;
  if (!into.includes(h) && !others.includes(h)) into.push(h);
  return null;
}

function addExtra() {
  if (collaborators.value >= COLLABORATORS_MAX) return;
  extraError.value = addHandle(extraDraft.value, extras.value, []);
  if (!extraError.value) extraDraft.value = '';
}

function addTag() {
  if (tags.value.length >= TAGS_MAX) return;
  tagError.value = addHandle(tagDraft.value, tags.value, []);
  if (!tagError.value) tagDraft.value = '';
}

const remove = (from: string[], h: string) => from.splice(from.indexOf(h), 1);

/** Instagram off: the on-air widget still saves its Telegram message. */
const canSave = computed(() => !instagramOff.value || tgPart.value);

async function saveTelegram() {
  const text = tgText.value.trim();
  tg.value = text
    ? await telegramOnAirApi.save(props.showId, { text })
    : await telegramOnAirApi.cancel(props.showId);
}

async function schedule() {
  if (!valid.value || saving.value || sent.value || !canSave.value) return;
  saving.value = true;
  error.value = null;
  const photo = image.value === 'upload' && imageKey.value ? { image_key: imageKey.value } : {};
  try {
    if (!instagramOff.value)
      await announcementsApi.save(
        props.showId,
        props.slot,
        booked.value
          ? {
              headline: headline.value.trim(),
              // The pre story has no caption and no people.
              caption: feed.value ? caption.value.trim() : '',
              image_source: image.value,
              ...photo,
              layout: layout.value,
              // The Show's handles are in extra_collaborators now (flow rev 55).
              collaborator: false,
              ...(feed.value ? { extra_collaborators: extras.value, user_tags: tags.value } : {}),
              ...(when.value === NOW
                ? { send_now: true }
                : when.value
                  ? { scheduled_at: when.value }
                  : {}),
            }
          : {
              headline: '',
              caption: '',
              image_source: image.value,
              ...photo,
              layout: 'band',
              // A story takes no collaborator.
              collaborator: false,
            }
      );
    if (tgPart.value) await saveTelegram();
    emit('done');
  } catch (e) {
    // A 409 names the taken slot or the limit.
    error.value = e instanceof Error ? e.message : 'Could not schedule the post';
  } finally {
    saving.value = false;
  }
}

/** A set-up post that is not sent can be cancelled here (the tile has no Cancel). */
const canCancel = computed(() => !loading.value && editable(current.value));
const cancelLabel = computed(() => `Cancel ${SLOT_NAMES[props.slot].toLowerCase()}`);

async function cancelPost() {
  if (!window.confirm(`${cancelLabel.value}?`)) return;
  saving.value = true;
  error.value = null;
  try {
    await announcementsApi.cancel(props.showId, props.slot);
    emit('done');
  } catch (e) {
    error.value = e instanceof Error ? e.message : 'Could not cancel the announcement';
  } finally {
    saving.value = false;
  }
}

function picked(value: string) {
  when.value = value;
  picking.value = false;
}
</script>

<template>
  <div class="composer cols">
    <section class="board-card main">
      <div class="board-card-body">
        <fieldset
          data-tour="post-image"
          :class="['group', { ig: withTelegram }]"
          :disabled="sent || loading"
        >
          <h2 v-if="withTelegram" class="board-card-title">
            <EpisodeIcon name="instagram" :size="20" />Instagram story
          </h2>
          <h2 v-else class="board-card-title"><BoardIcon name="image" />Image</h2>
          <div class="choices">
            <label class="check"
              ><input v-model="image" type="radio" value="cover" />Episode cover</label
            >
            <label class="check"
              ><input v-model="image" type="radio" value="upload" />Upload a photo</label
            >
            <label class="check"
              ><input v-model="image" type="radio" value="guest" />Guest photo</label
            >
          </div>
          <template v-if="image === 'upload'">
            <input
              type="file"
              accept="image/jpeg,image/png"
              aria-label="Photo file"
              :disabled="uploading"
              @change="pickPhoto"
            />
            <ImageCropDialog ref="cropDialog" title="Crop photo" />
            <p class="hint">
              {{
                uploading
                  ? 'Uploading photo…'
                  : imageKey
                    ? 'Photo uploaded.'
                    : `JPEG or PNG, max ${PHOTO_MAX_MB} MB.`
              }}
            </p>
            <p v-if="photoError" class="field-error">{{ photoError }}</p>
          </template>
          <p class="hint">The station frame, font and filter are added.</p>
          <template v-if="booked">
            <label class="field">
              <span class="label">Headline on the image</span>
              <input v-model="headline" type="text" class="input" />
              <span class="hint"
                >Show name, date and time are added below it. {{ headline.length }} /
                {{ HEADLINE_MAX }}</span
              >
            </label>
            <p v-if="headlineError" class="field-error">{{ headlineError }}</p>
          </template>
          <template v-if="feed">
            <label class="field">
              <span class="label">Caption</span>
              <textarea v-model="caption" class="input" rows="5"></textarea>
              <span class="hint"
                >Date, time, the link and the station hashtags are added at the end.
                {{ caption.length }} / {{ CAPTION_MAX }}</span
              >
            </label>
            <p v-if="captionError" class="field-error">{{ captionError }}</p>
          </template>
        </fieldset>

        <fieldset
          v-if="withTelegram"
          class="group tg"
          :disabled="sent || tgSent || loading || !telegramOn"
        >
          <h2 class="board-card-title">
            <EpisodeIcon name="telegram" :size="20" />Telegram message
          </h2>
          <label class="field">
            <span class="label">Message</span>
            <textarea
              v-model="tgText"
              class="input"
              rows="4"
              placeholder="We are live now on Moafunk!"
            ></textarea>
            <span class="hint"
              >Goes to the Moafunk Telegram channel with the episode cover, pinned while you are on
              air. Leave it empty for no message. {{ tgText.length }} / {{ TG_MAX }}</span
            >
          </label>
          <p v-if="!telegramOn" class="hint">Telegram is temporarily not available.</p>
          <p v-if="tgError" class="field-error">{{ tgError }}</p>
          <p v-if="tg?.state === 'failed' && tg.error" class="field-error">{{ tg.error }}</p>
        </fieldset>

        <div v-if="slot === 'post'" data-tour="post-snippets" class="group">
          <h2 class="board-card-title"><BoardIcon name="music" />Snippets</h2>
          <SnippetEditor :key="showId" :show-id="showId" @change="snippets = [...$event]" />
          <p class="hint">
            {{
              snippets.length
                ? 'They go into the post as video slides after the image, with a moving waveform.'
                : 'No snippets placed. The post is one image.'
            }}
          </p>
        </div>

        <fieldset v-if="feed" data-tour="post-people" class="group" :disabled="sent || loading">
          <h2 class="board-card-title"><BoardIcon name="users" />People</h2>
          <div class="people">
            <label class="field">
              <span class="label">Collaborators</span>
              <span class="add">
                <input
                  v-model="extraDraft"
                  type="text"
                  class="input"
                  placeholder="@account"
                  :disabled="collaborators >= COLLABORATORS_MAX"
                  @keydown.enter.prevent="addExtra"
                />
                <BaseButton
                  variant="secondary"
                  :disabled="collaborators >= COLLABORATORS_MAX || !extraDraft.trim()"
                  @click="addExtra"
                  >Invite</BaseButton
                >
              </span>
            </label>
            <ul v-if="extras.length" class="chips">
              <li v-for="h in extras" :key="h">
                @{{ h }}
                <button
                  type="button"
                  class="chip-x"
                  :aria-label="`Remove @${h}`"
                  @click="remove(extras, h)"
                >
                  <BoardIcon name="close" :size="14" />
                </button>
              </li>
            </ul>
            <p class="hint">
              Up to {{ COLLABORATORS_MAX }} in total. Instagram asks each one to accept; then the
              post also shows on their profile.
            </p>
            <p v-if="extraError" class="field-error">{{ extraError }}</p>
          </div>
          <div class="people">
            <label class="field">
              <span class="label">Tag people</span>
              <span class="add">
                <input
                  v-model="tagDraft"
                  type="text"
                  class="input"
                  placeholder="@guest"
                  :disabled="tags.length >= TAGS_MAX"
                  @keydown.enter.prevent="addTag"
                />
                <BaseButton
                  variant="secondary"
                  :disabled="tags.length >= TAGS_MAX || !tagDraft.trim()"
                  @click="addTag"
                  >Tag</BaseButton
                >
              </span>
            </label>
            <ul v-if="tags.length" class="chips">
              <li v-for="h in tags" :key="h">
                @{{ h }}
                <button
                  type="button"
                  class="chip-x"
                  :aria-label="`Remove @${h}`"
                  @click="remove(tags, h)"
                >
                  <BoardIcon name="close" :size="14" />
                </button>
              </li>
            </ul>
            <p class="hint">Guests, artists or labels on the image. No invite needed.</p>
            <p v-if="tagError" class="field-error">{{ tagError }}</p>
          </div>
        </fieldset>

        <fieldset data-tour="post-when" class="group" :disabled="sent || loading">
          <h2 class="board-card-title"><BoardIcon name="calendar" />When</h2>
          <!-- Read by the flow check as "Goes out | <time> · <in n days>". -->
          <button v-if="booked && whenAt" type="button" class="goes-out" @click="picking = true">
            <span class="go-head">Goes out</span><span class="sep"> | </span
            ><span class="go-at">{{ whenAt }}</span
            ><template v-if="whenRel"
              ><span class="sep"> · </span><span class="go-rel">{{ whenRel }}</span></template
            >
          </button>
          <button v-else-if="booked" type="button" class="goes-out book" @click="picking = true">
            <BoardIcon name="calendar" />Book a time
          </button>
          <p v-if="whenLine" class="when-line" role="status">{{ whenLine }}</p>
        </fieldset>
        <BaseModal :open="picking" size="lg" @close="picking = false">
          <div v-if="picking && show && slot !== 'onair'" class="host-page">
            <BookTime
              :show-id="showId"
              :slot="slot"
              :show="show"
              :picked="when === NOW ? null : when"
              :post-now="postNow"
              @pick="picked"
              @cancel="picking = false"
            />
          </div>
        </BaseModal>
      </div>
    </section>

    <section data-tour="post-preview" class="board-card side">
      <div class="board-card-head">
        <h2 class="board-card-title"><BoardIcon name="eye" />Preview</h2>
      </div>
      <div class="board-card-body">
        <img
          v-if="preview"
          :class="['preview', { story: !feed }]"
          :src="preview"
          :alt="previewAlt"
        />
        <ol v-if="slot === 'post' && snippets.length" class="slides">
          <li v-for="(s, i) in snippets" :key="s.slot">
            <img v-if="preview" class="slide-thumb" :src="preview" alt="" />
            <span class="slide-name"
              >Slide {{ i + 2 }} · Snippet {{ s.slot }} · {{ s.length }} s</span
            >
          </li>
        </ol>
        <p v-if="feed && caption.trim()" class="caption-preview">
          <b>moafunk_radio</b> {{ caption.trim() }}
        </p>
        <p v-if="instagramOff" class="notice">{{ INSTAGRAM_OFF_NOTE }}</p>
        <p v-if="paused" class="notice">{{ PAUSED_NOTE }}</p>
        <p v-if="needsApproval" class="hint">
          An admin checks this post first. It is scheduled after the approval.
        </p>
        <p class="notice">
          After it is posted, the {{ feed ? 'caption' : 'story' }} cannot be changed. Until then you
          can edit or cancel it here.
        </p>
        <p class="hint">Uses {{ used }} of {{ EPISODE_LIMIT }} announcements for this episode.</p>
        <p v-if="error" class="field-error" role="alert">{{ error }}</p>
        <div class="actions">
          <BaseButton
            v-if="canCancel"
            variant="secondary"
            class="cancel-post"
            :disabled="saving"
            @click="cancelPost"
            >{{ cancelLabel }}</BaseButton
          >
          <BaseButton variant="secondary" @click="emit('cancel')">Cancel</BaseButton>
          <BaseButton
            class="xl"
            :disabled="!valid || sent || !canSave"
            :loading="saving"
            @click="schedule"
            >{{ action }}</BaseButton
          >
        </div>
      </div>
    </section>
  </div>
</template>

<style scoped>
.group {
  display: flex;
  flex-direction: column;
  gap: var(--spacing-md);
  margin: 0 0 var(--spacing-lg);
  padding: 0;
  border: 0;
  min-width: 0;
}

.group:last-child {
  margin-bottom: 0;
}

/* On-air widget (#1056): Instagram pink, Telegram blue, each a framed group. */
.group.ig,
.group.tg {
  padding: 14px 16px;
  border: 1px solid;
  border-radius: var(--radius-lg);
}

.group.ig {
  border-color: rgb(225 48 108 / 55%);
}

.group.tg {
  border-color: rgb(42 171 238 / 55%);
}

.group.ig > .board-card-title {
  color: #e1306c;
}

.group.tg > .board-card-title {
  color: #2aabee;
}

.field {
  display: flex;
  flex-direction: column;
  gap: var(--spacing-xs);
}

.input {
  color: var(--color-text);
  padding: var(--spacing-sm) var(--spacing-md);
}

.choices {
  display: flex;
  flex-wrap: wrap;
  gap: 4px 20px;
}

.hint {
  margin: 0;
  color: var(--color-text-muted);
  font-size: var(--font-size-sm);
  font-weight: 400;
}

.notice {
  margin: 0;
  padding: 12px 14px;
  border: 1px solid #6b5a1e;
  border-radius: var(--radius-lg);
  color: #f3d77a;
}

/* People: a text field with its button, then the added accounts as chips. */
.people {
  display: flex;
  flex-direction: column;
  gap: var(--spacing-xs);
}

.add {
  display: flex;
  gap: var(--spacing-sm);
}

.add .input {
  flex: 1;
  min-width: 0;
}

.chips {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  margin: 0;
  padding: 0;
  list-style: none;
}

.chips li {
  display: inline-flex;
  align-items: center;
  gap: 2px;
  min-height: 36px;
  padding: 0 2px 0 12px;
  border-radius: 999px;
  background: #23233d;
  font-size: var(--font-size-sm);
}

.chip-x {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 32px;
  height: 32px;
  padding: 0;
  border: 0;
  border-radius: 50%;
  background: none;
  color: #a0a0b4;
  cursor: pointer;
}

.chip-x:focus-visible {
  outline: 2px solid var(--color-primary);
}

/* When: the booked time, large; a click opens Book a time. */
.goes-out {
  display: flex;
  flex-direction: column;
  gap: 4px;
  width: 100%;
  padding: 12px 14px;
  border: 1px solid #34345a;
  border-radius: var(--radius-lg);
  background: #1b1b38;
  color: var(--color-text);
  font: inherit;
  text-align: left;
  cursor: pointer;
}

.goes-out.book {
  flex-direction: row;
  align-items: center;
  gap: 10px;
  border: 1.5px dashed var(--color-primary);
  background: transparent;
  color: var(--color-primary);
  font-weight: 600;
}

.go-head {
  display: flex;
  justify-content: space-between;
  color: #8e8ea4;
  font-size: 11px;
  font-weight: 700;
  letter-spacing: 0.14em;
  text-transform: uppercase;
}

/* Shown, not read: the flow check reads the row as "Goes out | <time>". */
.go-head::after {
  content: 'Change';
  color: var(--color-primary);
}

.go-at {
  font-size: 18px;
  font-weight: 600;
}

.go-rel {
  color: #a5a5b8;
  font-size: var(--font-size-sm);
}

.sep {
  position: absolute;
  width: 1px;
  height: 1px;
  overflow: hidden;
  clip: rect(0, 0, 0, 0);
}

.when-line {
  margin: 0;
  padding: 12px 14px;
  border-radius: var(--radius-lg);
  background: #1a1a33;
}

.preview {
  width: 100%;
  aspect-ratio: 4 / 5;
  object-fit: cover;
  border-radius: var(--radius-lg);
  background: #07071a;
}

/* The video slides after the image: a small copy of it and the name. */
.slides {
  display: flex;
  flex-direction: column;
  gap: var(--spacing-sm);
  margin: 0;
  padding: 0;
  list-style: none;
}

.slides li {
  display: flex;
  align-items: center;
  gap: var(--spacing-sm);
}

.slide-thumb {
  width: 40px;
  aspect-ratio: 4 / 5;
  object-fit: cover;
  border-radius: var(--radius-sm, 4px);
}

.slide-name {
  flex: 1;
  min-width: 0;
  font-size: var(--font-size-sm);
}

.preview.story {
  aspect-ratio: 9 / 16;
  max-height: 480px;
  object-fit: contain;
}

.caption-preview {
  margin: 0;
  color: #d4d4de;
  font-size: var(--font-size-sm);
  line-height: 1.45;
  white-space: pre-line;
  display: -webkit-box;
  -webkit-line-clamp: 4;
  -webkit-box-orient: vertical;
  overflow: hidden;
}

.actions {
  display: flex;
  flex-wrap: wrap;
  justify-content: flex-end;
  gap: var(--spacing-md);
}

.sr-only {
  position: absolute;
  width: 1px;
  height: 1px;
  padding: 0;
  margin: -1px;
  overflow: hidden;
  clip: rect(0, 0, 0, 0);
  white-space: nowrap;
  border: 0;
}
</style>

<script setup lang="ts">
import { computed, reactive, ref, useId, watch } from 'vue';
import { BaseButton } from '@shared/components';
import {
  announcementsApi,
  seriesApi,
  type Announcement,
  type AnnouncementSlot,
  type AnnouncementStatus,
  type ShowDetail,
  type TelegramOnAir,
} from '../api';
import {
  editable,
  inSlot,
  INSTAGRAM_OFF_NOTE,
  movedNote,
  NOT_READY_NOTE,
  PAUSED_NOTE,
  postTime,
  PUBLIC_TRACK_NOTE,
  SLOT_NAMES,
  unsetNote,
  untilText,
} from '../promotion';
import BoardIcon from './BoardIcon.vue';
import InstagramField from './InstagramField.vue';
import EpisodeCard from './episode/EpisodeCard.vue';
import EpisodeIcon from './episode/EpisodeIcon.vue';
import { episodeTimes, type EpisodePhase, type StepState, type Tone } from './episode/phase';

// Instagram card of the episode page (tab 4, no step; #1052, #1091): one tile per
// Instagram slot in time order (Before, On air, After). Each tile shows its
// picture, one status line, when it goes out and one button. The GOES OUT box
// only shows the time (flow rev 69): the post and its time are set up in the
// post widget (`compose`), whose When part books it. Other hosts see
// the same tiles without buttons, and pictures only of sent posts.
// The On air tile also holds the Telegram message to the Moafunk channel
// (#1056): a text bubble next to the story, Instagram pink, Telegram blue.
// Under the tiles, the Show's Instagram handles (flow rev 56): the owner and
// its co-hosts change them, each change saved at once; the list also follows
// the Show's hosts (server side).

type Row = Announcement | AnnouncementStatus;

const props = defineProps<{
  show: ShowDetail;
  phase: EpisodePhase;
  /** The card frame: Instagram is no step, so it stays 'next' (flow rev 69). */
  state: StepState;
  announcements: Row[];
  /** An admin has paused all posting. */
  paused?: boolean;
  /** An admin turned Instagram off: nothing can be set up, edited or booked. */
  instagramOff?: boolean;
  /** Another host's episode: status, links and sent pictures only. */
  readOnly?: boolean;
  /** The on-air Telegram message; undefined when this viewer can't read it. */
  telegram?: TelegramOnAir | null;
  /** Bot, channel or the admin switch is off: the message can't be set up. */
  telegramOff?: boolean;
}>();
const emit = defineEmits<{ compose: [slot: AnnouncementSlot] }>();

const SLOTS = ['pre', 'onair', 'post'] as const;
const LABEL: Record<AnnouncementSlot, string> = { pre: 'Before', onair: 'On air', post: 'After' };
const ICON: Partial<Record<Tone, 'check' | 'clock' | 'close'>> = {
  green: 'check',
  blue: 'clock',
  amber: 'clock',
  red: 'close',
};

const uid = useId();
const busy = ref(false);
/** Pictures that did not load: the tile shows its frame instead. */
const broken = reactive(new Set<AnnouncementSlot>());

/** The Show's Instagram handles, as last saved. */
const handles = ref<string[]>([]);
watch(
  () => props.show.series_instagram_handles,
  (h) => (handles.value = [...(h ?? [])]),
  { immediate: true }
);
const savingHandles = ref(false);
const handlesError = ref<string | null>(null);
/** Only the owner and the Show's co-hosts change the list (not an episode co-host). */
const editHandles = computed(() => !props.readOnly && !!props.show.can_manage);

async function saveHandles(list: string[]) {
  const slug = props.show.series_slug;
  if (!slug || savingHandles.value) return;
  savingHandles.value = true;
  handlesError.value = null;
  try {
    handles.value = await seriesApi.setInstagram(slug, list);
  } catch (e) {
    handlesError.value = e instanceof Error ? e.message : 'Could not save the Instagram handles';
  } finally {
    savingHandles.value = false;
  }
}

const trackPublic = computed(() => !!props.show.soundcloud_public);
const upcoming = computed(() => props.show.episode_status === 'upcoming' && !props.show.on_air);
/** The episode start as an instant, for the on-air story and a closed pre slot. */
const start = computed(() => {
  const ms = episodeTimes(props.show).startMs;
  return ms === null ? null : new Date(ms).toISOString();
});

const cancelled = (slot: AnnouncementSlot) =>
  props.announcements.some((x) => x.slot === slot && x.state === 'cancelled');

/** A slot that can still be set up or booked: pre and the story until the show starts. */
const open = (slot: AnnouncementSlot) => slot === 'post' || upcoming.value;

/** Nothing to send yet: no row, or a time booked before the post (`draft`). */
const notSetUp = (a: Row | undefined) => !a || a.state === 'draft';

function status(slot: AnnouncementSlot, a: Row | undefined): { tone: Tone; text: string } {
  if (notSetUp(a)) {
    if (a?.scheduled_at && open(slot)) return { tone: 'amber', text: 'Booked · post not ready' };
    if (!open(slot)) return { tone: 'grey', text: 'Not sent' };
    return { tone: 'grey', text: cancelled(slot) ? 'Cancelled' : 'Not set up' };
  }
  switch (a!.state as string) {
    case 'sent':
      return { tone: 'green', text: 'Sent' };
    case 'failed':
      return { tone: 'red', text: 'Failed' };
    case 'rejected':
      return { tone: 'red', text: 'Rejected' };
    case 'pending_approval':
      return { tone: 'blue', text: 'Moafunk checks it' };
    case 'waiting_soundcloud':
      return { tone: 'amber', text: 'Ready · no time booked' };
    default:
      return { tone: 'blue', text: 'Scheduled' };
  }
}

/** The GOES OUT box: it only shows the time; the composer books it (flow rev 69). */
type Box = { kind: 'fixed'; head: string; at: string; rel: string };

function box(slot: AnnouncementSlot, a: Row | undefined): Box | null {
  if (a?.state === 'sent')
    return { kind: 'fixed', head: 'Went out', at: a.sent_at ? postTime(a.sent_at) : '', rel: '' };
  if (slot === 'onair')
    return start.value
      ? { kind: 'fixed', head: 'Goes out', at: postTime(start.value), rel: 'when you go live' }
      : null;
  if (!open(slot))
    return start.value
      ? { kind: 'fixed', head: 'Closed', at: postTime(start.value), rel: 'at your show start' }
      : null;
  const at = a?.scheduled_at;
  if (at) return { kind: 'fixed', head: 'Goes out', at: postTime(at), rel: untilText(at) };
  // A failed post is fixed in the post widget, not by a new time.
  if (props.readOnly || a?.state === 'failed') return null;
  return { kind: 'fixed', head: 'Goes out', at: 'No time yet', rel: '' };
}

interface Note {
  text: string;
  tone: 'amber' | 'red' | 'grey';
}

function notes(slot: AnnouncementSlot, a: Row | undefined): Note[] {
  const out: Note[] = [];
  if (!open(slot) && notSetUp(a) && slot === 'pre')
    out.push({ text: 'Only before the show. It can no longer go out.', tone: 'grey' });
  if (a && a.state === 'failed' && 'error' in a)
    out.push({ text: a.error || 'Instagram did not take the post.', tone: 'red' });
  if (slot === 'onair' && props.telegram?.state === 'failed')
    out.push({ text: props.telegram.error || 'Telegram did not take the message.', tone: 'red' });
  if (props.readOnly || !open(slot)) return out;
  const unset = unsetNote(a);
  if (unset) out.push({ text: unset, tone: 'amber' });
  if (a?.state === 'draft' && a.scheduled_at) out.push({ text: NOT_READY_NOTE, tone: 'amber' });
  else if (
    slot === 'post' &&
    !trackPublic.value &&
    a?.scheduled_at &&
    ['scheduled', 'pending_approval'].includes(a.state)
  )
    out.push({ text: PUBLIC_TRACK_NOTE, tone: 'amber' });
  const moved = a && 'requested_at' in a ? movedNote(a) : null;
  if (moved) out.push({ text: moved, tone: 'grey' });
  return out;
}

/** The Telegram message is set up (also sent or failed); cancelled counts as none. */
const tgSetUp = computed(() => !!props.telegram && props.telegram.state !== 'cancelled');

function tgStatus(): { tone: Tone; text: string } {
  switch (props.telegram?.state) {
    case 'sent':
      return { tone: 'green', text: 'Sent' };
    case 'failed':
      return { tone: 'red', text: 'Failed' };
    case 'scheduled':
      return { tone: 'blue', text: 'Scheduled' };
  }
  return upcoming.value ? { tone: 'grey', text: 'Not set up' } : { tone: 'grey', text: 'Not sent' };
}

/** Version of the slot's picture, when this viewer may load it. */
function version(a: Row | undefined): string | null {
  if (notSetUp(a)) return null;
  if ('updated_at' in a!) return a.updated_at;
  return a!.image_version ?? null;
}

interface Action {
  label: string;
  primary: boolean;
  off: boolean;
}

/** One button: Set up, or Edit. Sent posts get their link instead. */
function action(slot: AnnouncementSlot, a: Row | undefined): Action | null {
  if (props.readOnly || a?.state === 'sent') return null;
  // The story can be changed until go-live.
  const locked = slot === 'onair' && !upcoming.value;
  // The on-air widget also sets up the Telegram message, also with Instagram off.
  const tg = slot === 'onair' && props.telegram !== undefined;
  const off = busy.value || (!!props.instagramOff && !(tg && !props.telegramOff));
  if (editable(a) || (tg && tgSetUp.value))
    return { label: 'Edit', primary: false, off: off || locked };
  if (!open(slot)) return null;
  return { label: 'Set up', primary: true, off };
}

const tiles = computed(() =>
  SLOTS.map((slot) => {
    const a = inSlot(props.announcements, slot);
    const v = version(a);
    const act = action(slot, a);
    const st = status(slot, a);
    const tg = slot === 'onair' && props.telegram !== undefined ? tgStatus() : null;
    return {
      slot,
      label: LABEL[slot],
      name: SLOT_NAMES[slot],
      status: st,
      icon: ICON[st.tone] ?? null,
      picture:
        v && !broken.has(slot) ? announcementsApi.imageUrl(props.show.id, slot, v, 'thumb') : null,
      /** Without a picture: pink with a plus when the host can set it up now. */
      todo: !!act && open(slot) && !editable(a),
      /** On air: the Telegram message, its text in the bubble once set up. */
      tg: tg && {
        status: tg,
        icon: ICON[tg.tone] ?? null,
        text: tgSetUp.value ? props.telegram!.text : '',
        todo: !!act && upcoming.value && !tgSetUp.value && !props.telegramOff,
      },
      dim: st.text === 'Not sent',
      box: box(slot, a),
      notes: notes(slot, a),
      link: a?.state === 'sent' ? (a.permalink ?? null) : null,
      action: act,
    };
  })
);
</script>

<template>
  <EpisodeCard title="Instagram" :state="state" class="promotion">
    <template #icon><EpisodeIcon name="instagram" /></template>

    <template v-if="!readOnly">
      <p v-if="instagramOff" class="notice">{{ INSTAGRAM_OFF_NOTE }}</p>
      <p v-if="paused" class="notice">{{ PAUSED_NOTE }}</p>
    </template>
    <p class="handle">Posts go out on @moafunk_radio.</p>
    <div class="tiles">
      <div
        v-for="t in tiles"
        :key="t.slot"
        :class="['tile', t.slot, { dim: t.dim }]"
        role="group"
        :aria-labelledby="`${uid}-${t.slot}`"
      >
        <span class="tile-label" aria-hidden="true">{{ t.label }}</span>
        <span :class="['pic', t.slot === 'post' ? 'feed' : 'story']" aria-hidden="true">
          <img v-if="t.picture" :src="t.picture" alt="" @error="broken.add(t.slot)" />
          <span v-else :class="['frame', { todo: t.todo }]"
            ><BoardIcon v-if="t.todo" name="plus" :size="18"
          /></span>
          <span v-if="t.tg" :class="['bubble', { todo: t.tg.todo, set: t.tg.text }]"
            ><span v-if="t.tg.text" class="bubble-text">{{ t.tg.text }}</span
            ><BoardIcon v-else-if="t.tg.todo" name="plus" :size="18"
          /></span>
        </span>
        <!-- Name and status are one row for the flow check: "name | status". -->
        <ul class="tile-lines">
          <li>
            <b :id="`${uid}-${t.slot}`">{{ t.name }}</b>
            <span :class="['tile-status', t.status.tone]"
              ><BoardIcon v-if="t.icon" :name="t.icon" :size="14" />{{ t.status.text }}</span
            >
          </li>
          <li v-if="t.tg">
            <b>Telegram message</b>
            <span :class="['tile-status', t.tg.status.tone]"
              ><BoardIcon v-if="t.tg.icon" :name="t.tg.icon" :size="14" />{{
                t.tg.status.text
              }}</span
            >
          </li>
        </ul>
        <dl v-if="t.box" class="box fixed">
          <div>
            <dt class="box-head">{{ t.box.head }}</dt>
            <dd>
              <span class="box-at">{{ t.box.at }}</span
              ><template v-if="t.box.rel"
                ><span class="sep"> · </span><span class="box-rel">{{ t.box.rel }}</span></template
              >
            </dd>
          </div>
        </dl>
        <p v-for="n in t.notes" :key="n.text" :class="['tile-note', n.tone]">{{ n.text }}</p>
        <span class="tile-action">
          <a v-if="t.link" class="lnk" :href="t.link" target="_blank" rel="noopener"
            >{{ t.slot === 'post' ? 'View post' : 'View story' }}<EpisodeIcon name="external"
          /></a>
          <BaseButton
            v-else-if="t.action"
            variant="secondary"
            :class="{ setup: t.action.primary }"
            :disabled="t.action.off"
            :aria-describedby="`${uid}-${t.slot}`"
            @click="emit('compose', t.slot)"
            >{{ t.action.label }}</BaseButton
          >
        </span>
      </div>
    </div>

    <div v-if="show.series_slug && (editHandles || handles.length)" class="people">
      <InstagramField
        v-if="editHandles"
        :model-value="handles"
        :busy="savingHandles"
        @update:model-value="saveHandles"
      />
      <p v-else class="field">
        <span class="label">Instagram</span>
        <span>{{ handles.map((h) => `@${h}`).join(', ') }}</span>
      </p>
      <p class="hint">Invited as collaborators on the post-announcement.</p>
      <p v-if="handlesError" class="field-error" role="alert">{{ handlesError }}</p>
    </div>
  </EpisodeCard>
</template>

<style scoped>
/* The Show's Instagram handles under the tiles. */
.people {
  display: flex;
  flex-direction: column;
  gap: var(--spacing-xs);
  margin-top: var(--spacing-lg);
}

/* The card clips what sticks out, so the handle list opens inside it. */
.people :deep(.options) {
  position: static;
  margin-top: 4px;
}

.people > .field {
  display: flex;
  flex-direction: column;
  gap: var(--spacing-xs);
  margin: 0;
}

.people .label {
  font-size: var(--font-size-sm);
  color: var(--color-text-muted);
}

.people .hint {
  margin: 0;
  color: #a8a8bc;
  font-size: 13px;
}

.people .field-error {
  margin: 0;
  color: var(--color-error);
  font-size: var(--font-size-sm);
}

.handle {
  margin: 0 0 var(--spacing-md);
  color: #a8a8bc;
  font-size: 13px;
}

.notice {
  margin: 0 0 var(--spacing-md);
  padding: 12px 14px;
  border: 1px solid #6b5a1e;
  border-radius: var(--radius-lg);
  color: #f3d77a;
}

/* Three tiles in time order; on phones they stack as rows. */
.tiles {
  display: grid;
  grid-template-columns: repeat(3, minmax(0, 1fr));
  gap: 16px;
}

.tile {
  display: flex;
  flex-direction: column;
  gap: 12px;
  min-width: 0;
  padding: 16px;
  border: 1px solid #2a2a46;
  border-radius: 12px;
  background: #15152e;
}

.tile.dim {
  opacity: 0.55;
}

.tile-label {
  color: #8e8ea4;
  font-family: var(--font-family-mono, 'Courier New', monospace);
  font-size: 12px;
  font-weight: 700;
  letter-spacing: 0.14em;
  text-transform: uppercase;
}

/* The post picture in its real shape: feed 4:5, story 9:16. */
.pic {
  display: flex;
  align-items: center;
  justify-content: center;
  height: 150px;
  border-radius: 8px;
  background: #1b1b38;
}

.pic img,
.frame {
  width: 120px;
  height: 150px;
  box-sizing: border-box;
  border-radius: 6px;
  object-fit: cover;
}

.pic.story img,
.pic.story .frame {
  width: 84px;
}

.frame {
  display: flex;
  align-items: center;
  justify-content: center;
  border: 1.5px dashed #3a3a58;
}

.frame.todo {
  border-color: #e1306c;
  color: #e1306c;
}

/* On air: the Telegram message as a chat bubble next to the story (#1056). */
.pic.story {
  gap: 12px;
}

.bubble {
  display: flex;
  flex: 0 1 96px;
  align-items: center;
  justify-content: center;
  min-width: 40px;
  height: 64px;
  padding: 6px 8px;
  box-sizing: border-box;
  border: 1.5px dashed #3a3a58;
  border-radius: 12px 12px 12px 2px;
}

.bubble.todo {
  border-color: #2aabee;
  color: #2aabee;
}

.bubble.set {
  border: 1.5px solid #2aabee;
  background: rgb(42 171 238 / 12%);
}

.bubble-text {
  display: -webkit-box;
  overflow: hidden;
  color: #d4d4de;
  font-size: 11px;
  line-height: 1.3;
  -webkit-line-clamp: 3;
  -webkit-box-orient: vertical;
  overflow-wrap: anywhere;
}

.tile-lines {
  display: flex;
  flex-direction: column;
  gap: 10px;
  margin: 0;
  padding: 0;
  list-style: none;
}

.tile-lines li {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.tile-lines b {
  color: #fff;
  font-size: 16px;
}

.tile-status {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  font-size: 13px;
}

.tile-status.green {
  color: #6ee79a;
}

.tile-status.blue {
  color: #a3c4ff;
}

.tile-status.amber {
  color: #fbbf24;
}

.tile-status.red {
  color: #ffb3ab;
}

.tile-status.grey {
  color: #a5a5b8;
}

/* GOES OUT: when the post goes out, large. The composer books it. */
.box {
  display: flex;
  flex-direction: column;
  gap: 4px;
  width: 100%;
  margin: 0;
  padding: 12px;
  box-sizing: border-box;
  border: 1px solid #34345a;
  border-radius: 10px;
  background: #1b1b38;
  color: #f2f2f7;
  font: inherit;
  text-align: left;
}

.box.fixed {
  border-color: #2a2a46;
}

.box.fixed div {
  display: contents;
}

.box dd {
  display: flex;
  flex-direction: column;
  gap: 4px;
  margin: 0;
}

.box-head {
  display: flex;
  justify-content: space-between;
  color: #8e8ea4;
  font-family: var(--font-family-mono, 'Courier New', monospace);
  font-size: 11px;
  font-weight: 700;
  letter-spacing: 0.14em;
  text-transform: uppercase;
}

.box-at {
  font-size: 18px;
  font-weight: 600;
}

.box-rel {
  color: #a5a5b8;
  font-size: 13px;
}

/* Read as one line by the flow check, shown as lines. */
.sep {
  position: absolute;
  width: 1px;
  height: 1px;
  overflow: hidden;
  clip: rect(0, 0, 0, 0);
}

.tile-note {
  margin: -4px 0 0;
  font-size: 13px;
}

.tile-note.amber {
  color: #fbbf24;
}

.tile-note.red {
  color: #ffb3ab;
}

.tile-note.grey {
  color: #a5a5b8;
}

.tile-action {
  display: flex;
  flex-direction: column;
  margin-top: auto;
}

.lnk {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 6px;
  min-height: 44px;
  border: 1px solid #3a3a58;
  border-radius: 8px;
  color: var(--color-primary);
  font-weight: 700;
  font-size: var(--font-size-sm);
  text-decoration: none;
}

/* Set up: yellow outline. The page keeps one yellow button, in the current card. */
.host-page .tile-action :deep(button.base-button.setup) {
  border-color: var(--color-primary);
  color: var(--color-primary);
}

/* Phones: one row per slot, picture on the left. */
@media (max-width: 720px) {
  .tiles {
    grid-template-columns: 1fr;
    gap: 12px;
  }

  .tile {
    display: grid;
    grid-template-columns: 72px minmax(0, 1fr);
    column-gap: 16px;
    row-gap: 8px;
    align-items: start;
    padding: 14px;
  }

  .tile > .pic {
    grid-row: 1 / span 7;
    height: 90px;
    background: none;
  }

  .tile > :not(.pic) {
    grid-column: 2;
  }

  .pic img,
  .frame {
    width: 72px;
    height: 90px;
  }

  .pic.story img,
  .pic.story .frame {
    width: 51px;
  }

  /* The bubble goes under the story; the column is too narrow for both. */
  .tile > .pic.story {
    flex-direction: column;
    gap: 6px;
    height: auto;
  }

  .bubble {
    flex: none;
    width: 60px;
    height: 28px;
  }

  .bubble-text {
    display: none;
  }
}
</style>

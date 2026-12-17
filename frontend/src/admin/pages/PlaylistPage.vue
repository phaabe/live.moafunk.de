<script setup lang="ts">
import { computed, ref } from 'vue';
import { useRoute, useRouter } from 'vue-router';
import { BaseButton } from '@shared/components';
import { conflictUses, playlistsApi, type PlaylistSlot, type Use } from '../api';
import { usePlaylists } from '../composables/usePlaylists';
import BoardIcon from '../components/BoardIcon.vue';
import ConfirmDialog from '../components/playlists/ConfirmDialog.vue';
import JingleDialog from '../components/playlists/JingleDialog.vue';
import NameDialog from '../components/playlists/NameDialog.vue';
import PatternCover from '../components/playlists/PatternCover.vue';
import PlaylistDialog from '../components/playlists/PlaylistDialog.vue';
import PlaySetting from '../components/playlists/PlaySetting.vue';
import SlotDialog, { type SlotDraft } from '../components/playlists/SlotDialog.vue';
import PlaylistTracks from '../components/playlists/PlaylistTracks.vue';
import { linksInto, listText, targetText } from '../components/playlists/variants';
import {
  countText,
  jingleText,
  mondayOf,
  playsTimes,
  slotDays,
  slotRepeats,
} from '../components/playlists/weekPlan';

// Flow screen `playlist` (rev 122): one playlist. The info card on top has
// Shuffle and Jingles; the tracks with their variants and links on the left,
// when it plays and who links it on the right.

const route = useRoute();
const router = useRouter();
const id = Number(route.params.id);
const { info, error, change, berlin, plan, canChange } = usePlaylists();

const playlist = computed(() => info.value?.playlists.find((p) => p.id === id));
const standard = computed(() => info.value?.playlists.find((p) => p.standard));
const slots = computed(() => info.value?.slots.filter((s) => s.playlist_id === id) ?? []);
const playing = computed(
  () =>
    !!playlist.value &&
    info.value?.state === 'ok' &&
    !info.value.live &&
    info.value.now?.playlist === playlist.value.name
);
/** " · until 22:00", when the plan says it. */
const until = computed(() =>
  plan.value.playlist?.id === id && plan.value.next ? ` · until ${plan.value.next.from}` : ''
);

const open = ref<'edit' | 'delete' | 'jingles' | SlotDraft | null>(null);
const busy = ref(false);

async function run(what: () => Promise<unknown>) {
  busy.value = true;
  const ok = await change(what);
  busy.value = false;
  if (ok) open.value = null;
  return ok;
}

function toggle(key: 'shuffle' | 'jingles') {
  const p = playlist.value!;
  const on = !p[key];
  void change(
    () => playlistsApi.update(id, { [key]: on }),
    () => (p[key] = on)
  );
}

/** Other playlists that link this one or one of its variants. */
const linkedInto = computed(() =>
  playlist.value && info.value ? linksInto(playlist.value, info.value.playlists) : []
);
/** "Dub can't be deleted. Groove links Dub · Late night. Remove that link first." */
const deleteBlocked = ref<string | null>(null);
/** From the links this page knows; on a 409 from the server's uses (link, standard). */
function blockedText(uses: Use[]) {
  const name = playlist.value!.name;
  if (uses.some((u) => u.kind === 'standard'))
    return `${name} can't be deleted. It is the standard playlist. An admin must make another playlist the standard first.`;
  const names = uses.filter((u) => u.kind === 'link').map((u) => u.name);
  const links = linkedInto.value.map(({ by, link }) => `${by.name} links ${link.name}`);
  const why = links.length
    ? listText(links)
    : `${listText(names)} ${names.length === 1 ? 'links' : 'link'} it`;
  const one = (links.length || names.length) === 1;
  return `${name} can't be deleted. ${why}. Remove ${one ? 'that link' : 'those links'} first.`;
}
function askDelete() {
  deleteBlocked.value = linkedInto.value.length ? blockedText([]) : null;
  open.value = 'delete';
}

async function remove() {
  let uses: Use[] | null = null;
  const ok = await run(async () => {
    try {
      await playlistsApi.remove(id);
    } catch (e) {
      uses = conflictUses(e);
      if (!uses) throw e;
    }
  });
  if (uses) {
    open.value = 'delete';
    deleteBlocked.value = blockedText(uses);
  } else if (ok) void router.push({ name: 'playlists' });
}

/** "Its 3 variants and its 3 times in the week plan are deleted. …" */
const deleteText = computed(() => {
  const variants = playlist.value?.variants.length ?? 0;
  const times = slots.value.length;
  const what = [
    variants && `its ${countText(variants, 'variant')}`,
    times && `its ${countText(times, 'time')} in the week plan`,
  ].filter(Boolean);
  const text = what.join(' and ');
  return [
    text &&
      `${text[0].toUpperCase()}${text.slice(1)} ${variants + times === 1 ? 'is' : 'are'} deleted.`,
    'Its tracks stay in the track library.',
    'This cannot be undone.',
    times &&
      standard.value?.id !== id &&
      `${standard.value?.name ?? 'Nothing'} plays at those times.`,
  ]
    .filter(Boolean)
    .join(' ');
});

const times = (s: PlaylistSlot) => `${s.start}–${s.end}`;

const shuffleText = computed(() => {
  const { shuffle, jingles } = playlist.value!;
  const what = jingles ? 'Tracks and jingles' : 'Tracks';
  return shuffle
    ? `${what} are mixed. Each track plays once before it starts again.`
    : `${what} play from top to bottom. Drag a track to move it.`;
});
</script>

<template>
  <div class="host-page">
    <router-link :to="{ name: 'playlists' }" class="back-link"
      ><BoardIcon name="back" :size="16" />Playlists</router-link
    >
    <p v-if="error" class="field-error" role="alert">{{ error }}</p>
    <p v-else-if="info && !playlist" class="empty">This playlist does not exist.</p>
    <template v-if="info && playlist">
      <section class="board-card pl-info" :aria-label="playlist.name">
        <div class="pl-top">
          <PatternCover :name="playlist.name" class="cover" />
          <div class="pl-top-text">
            <h1 class="page-title">{{ playlist.name }}</h1>
            <p>
              <template v-for="(t, i) in playsTimes(playlist, info.slots)" :key="t"
                ><template v-if="i"> · </template><span>{{ t }}</span></template
              >
            </p>
            <span v-if="playing" class="pl-tag playing"
              ><BoardIcon name="music" :size="12" />Playing now{{ until }}</span
            >
          </div>
          <BaseButton variant="secondary" :disabled="!canChange" @click="open = 'edit'"
            ><BoardIcon name="pencil" :size="16" />Edit</BaseButton
          >
        </div>
        <div class="pl-how" data-tour="pl-how">
          <PlaySetting
            icon="shuffle"
            title="Shuffle"
            :on="playlist.shuffle"
            :disabled="!canChange"
            @toggle="toggle('shuffle')"
            >{{ shuffleText }}</PlaySetting
          >
          <div class="pl-rule"></div>
          <PlaySetting
            icon="jingle"
            title="Jingles"
            :on="playlist.jingles"
            :disabled="!canChange"
            @toggle="toggle('jingles')"
            ><template v-if="playlist.jingles"
              >{{ jingleText(playlist) }}.
              <button type="button" class="change" :disabled="!canChange" @click="open = 'jingles'">
                Change
              </button></template
            ><template v-else>No jingles while this playlist plays.</template></PlaySetting
          >
        </div>
      </section>

      <div class="cols">
        <PlaylistTracks
          class="main"
          :playlist="playlist"
          :playlists="info.playlists"
          :slots="info.slots"
          :standard-variants="info.standard_variants ?? []"
          :can-change="canChange"
          :sortable="!playlist.shuffle"
          :playing="playing && !info.now?.jingle ? info.now?.song_id : null"
          :change="change"
        >
          <template #empty
            >It is skipped until it has tracks.<template v-if="standard && standard.id !== id">
              {{ standard.name }} plays in its place.</template
            ></template
          >
        </PlaylistTracks>

        <div class="side">
          <section class="board-card" data-tour="pl-when">
            <div class="board-card-head">
              <h2 class="board-card-title"><BoardIcon name="clock" :size="16" />When it plays</h2>
              <router-link :to="{ name: 'playlist-week' }" class="pl-link"
                ><span>Week plan</span><BoardIcon name="chevron" :size="14"
              /></router-link>
            </div>
            <div class="pl-col">
              <ul v-if="slots.length" class="slots">
                <li v-for="s in slots" :key="s.id" :class="s.target">
                  <div>
                    <span class="slot-time">{{ slotDays(s) }} · {{ times(s) }}</span
                    ><span class="slot-repeat"
                      >{{ targetText(s, playlist) }}{{ s.week ? ` · ${slotRepeats(s)}` : '' }}</span
                    >
                  </div>
                  <button
                    type="button"
                    class="pl-icon-button"
                    :aria-label="`Edit ${slotDays(s)} ${times(s)}`"
                    :disabled="!canChange"
                    @click="open = s"
                  >
                    <BoardIcon name="pencil" />
                  </button>
                </li>
              </ul>
              <BaseButton
                variant="secondary"
                :disabled="!canChange"
                @click="open = { playlist_id: id }"
                ><BoardIcon name="plus" :size="16" />Add time</BaseButton
              >
            </div>
          </section>
          <section v-if="linkedInto.length" class="board-card">
            <div class="board-card-head">
              <h2 class="board-card-title"><BoardIcon name="link" :size="16" />Linked into</h2>
            </div>
            <p class="pl-col pl-text">
              {{ linkedInto.map(({ by, link }) => `${by.name} links ${link.name}.`).join(' ') }}
              Changes here show up there.
            </p>
          </section>
        </div>
      </div>

      <NameDialog
        v-if="open === 'edit'"
        :playlist="playlist"
        :playlists="info.playlists"
        :busy="busy"
        @close="open = null"
        @save="(name) => run(() => playlistsApi.update(id, { name }))"
        @remove="askDelete"
      />
      <JingleDialog
        v-else-if="open === 'jingles'"
        :playlist="playlist"
        :busy="busy"
        @close="open = null"
        @save="(jingle_set) => run(() => playlistsApi.update(id, { jingle_set }))"
      />
      <PlaylistDialog
        v-else-if="open === 'delete' && deleteBlocked"
        :title="`Delete ${playlist.name}?`"
        @close="open = null"
      >
        <p>{{ deleteBlocked }}</p>
        <div class="pl-actions">
          <BaseButton data-focus @click="open = null">OK</BaseButton>
        </div>
      </PlaylistDialog>
      <ConfirmDialog
        v-else-if="open === 'delete'"
        :title="`Delete ${playlist.name}?`"
        action="Delete"
        :busy="busy"
        @close="open = null"
        @confirm="remove"
        >{{ deleteText }}</ConfirmDialog
      >
      <SlotDialog
        v-else-if="open"
        :draft="open"
        :playlists="info.playlists"
        :slots="info.slots"
        :week="mondayOf(berlin.date)"
        :busy="busy"
        @close="open = null"
        @save="(slot) => run(() => playlistsApi.saveSlot(slot))"
      />
    </template>
  </div>
</template>

<style scoped>
.back-link {
  text-decoration: none;
}

.host-page .pl-info {
  display: flex;
  flex-wrap: wrap;
  border-color: #43357f;
}

.pl-top {
  flex: 1 1 340px;
  min-width: 0;
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 16px 20px;
  padding: 20px;
}

.pl-how {
  flex: 1 1 340px;
  min-width: 0;
  box-sizing: border-box;
  display: flex;
  flex-direction: column;
  justify-content: center;
  gap: 10px;
  /* The line sits on top when it wraps, on the left when side by side. */
  margin: -1px 0 0 -1px;
  padding: 14px 20px;
  border-top: 1px solid #2a2a42;
  border-left: 1px solid #2a2a42;
}

.change {
  min-height: 24px;
  padding: 0 4px;
  border: 0;
  background: none;
  color: var(--color-playlist-text);
  font: inherit;
  font-weight: 600;
  text-decoration: underline;
  cursor: pointer;
}

.cover {
  width: 96px;
  height: 96px;
  border-radius: 12px;
}

.pl-top-text {
  flex: 1 1 180px;
  min-width: 0;
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 8px;
}

.pl-top-text h1 {
  max-width: 100%;
  overflow-wrap: anywhere;
}

.pl-top-text p {
  margin: 0;
  color: #c8c8d4;
  font-size: 15px;
  font-weight: 600;
}

.pl-top-text p span {
  white-space: nowrap;
}

.side {
  display: flex;
  flex-direction: column;
  gap: var(--spacing-lg);
}

.side .board-card-title svg {
  color: #8e8ea4;
}

.slots {
  display: flex;
  flex-direction: column;
  gap: 8px;
  margin: 0;
  padding: 0;
  list-style: none;
}

.slots li {
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 8px 4px 8px 12px;
  border: 1px solid #2a2a42;
  border-radius: var(--radius-lg);
  background: #06060f;
}

.slots li::before {
  flex: none;
  width: 6px;
  height: 32px;
  border-radius: 3px;
  background: #5b3fc4;
  content: '';
}

.slots li.variants::before {
  background: #7ea2ff;
}

.slots li.random::before {
  background: repeating-linear-gradient(180deg, #7ea2ff 0 6px, #ffb35c 6px 12px);
}

.slots li > div {
  flex: 1;
  min-width: 0;
}

.slot-time,
.slot-repeat {
  display: block;
}

.slot-time {
  color: #fff;
  font-weight: 700;
}

.slot-repeat {
  color: #a0a0b4;
  font-size: 13px;
}
</style>

<script setup lang="ts">
import { computed, ref } from 'vue';
import { BaseButton } from '@shared/components';
import type { EpisodeReruns, SeriesHost, ShowDetail } from '../../api';
import { episodeDay } from '../../episodeRow';
import { briefsOf, rerunLine } from '../../reruns';
import BoardIcon from '../BoardIcon.vue';
import EpisodeDetailsCard from '../EpisodeDetailsCard.vue';
import { episodeHostsText, hostGroups, profilePath } from '../show-page/showPage';
import { useAuthStore } from '../../stores/auth';
import EpisodeIcon from './EpisodeIcon.vue';
import { timeRange, type EpisodePhase } from './phase';

// Heading box of the episode page (#1052, flow rev 141): cover, date and time
// with the status pill, title, description, hosts and mode as read-only text,
// then the reruns line. Edit (the episode's hosts, in every phase) turns it
// into the form, which also holds Add to calendar and the reruns; read-only
// during Show time.

const props = defineProps<{
  show: ShowDetail;
  phase: EpisodePhase;
  /** One of the episode's hosts: may edit (only the danger zone during Show time). */
  canEdit?: boolean;
  /** The reruns line and the form's Reruns; null hides both. */
  reruns?: EpisodeReruns | null;
  /** The Reruns view is open below the heading. */
  rerunsOpen?: boolean;
}>();
const emit = defineEmits<{
  saved: [];
  hosts: [hosts: SeriesHost[]];
  left: [];
  reruns: [];
  /** Part of a Save went through before an error: reload the episode and its reruns. */
  refresh: [];
}>();

const editing = ref(false);

/** The episode's hosts (#1047): the Show's hosts, then the episode's own co-hosts. */
const hostCount = computed(() => props.show.hosts?.length ?? (props.show.host_username ? 1 : 0));
const hostsText = computed(() =>
  props.show.hosts ? episodeHostsText(props.show.hosts) : (props.show.host_username ?? '')
);
/** Name groups ("lena, jonas · mira"); read-only, each name opens the host's profile (#1117). */
const hostNames = computed<string[][]>(() =>
  props.show.hosts
    ? hostGroups(props.show.hosts).map((g) => g.map((h) => h.username))
    : props.show.host_username
      ? [[props.show.host_username]]
      : []
);
const auth = useAuthStore();
const when = computed(() =>
  [episodeDay(props.show.date), timeRange(props.show)].filter(Boolean).join(' · ')
);
const description = computed(() => props.show.description);
const cover = computed(() => props.show.series_cover_url ?? props.show.cover_url ?? null);
const coverSrcset = computed(
  () =>
    (props.show.series_cover_url ? props.show.series_cover_srcset : props.show.cover_srcset) ??
    undefined
);
const showName = computed(() => props.show.series_name ?? props.show.title);
const mode = computed(() => (props.show.stream_mode === 'prerecorded' ? 'Pre-recorded' : 'Live'));

const STATUS = {
  upcoming: 'Upcoming',
  finished: 'Finished',
};
const pill = computed(() => {
  const s = props.show;
  // No "until": the time is on the same line.
  if (s.on_air) return { tone: 'live', text: 'On air' };
  if (props.phase === 'live') return { tone: 'warn', text: 'Show time' };
  const text = s.episode_status_label || STATUS[s.episode_status ?? 'upcoming'];
  if (s.episode_status === 'finished') return { tone: 'ok', text };
  if (props.phase === 'post') return { tone: 'wait', text };
  return { tone: 'idle', text };
});

/** The reruns as small badges, or one word ("None planned"); null while unknown. */
const rerunsRow = computed(() => {
  if (!props.reruns) return null;
  const line = rerunLine(briefsOf(props.reruns.reruns));
  if (!line) return { note: 'None planned', parts: [] };
  return line.parts.length ? { note: '', parts: line.parts } : { note: line.lead, parts: [] };
});

function saved() {
  editing.value = false;
  emit('saved');
}
</script>

<template>
  <section
    :class="['ep-head', { editing }]"
    :aria-label="editing ? 'Episode details, editing' : 'Episode details'"
  >
    <EpisodeDetailsCard
      v-if="editing && canEdit"
      :show="show"
      :read-only="phase === 'live'"
      :reruns="reruns"
      :calendar="phase === 'pre'"
      @saved="saved"
      @refresh="emit('refresh')"
      @cancel="editing = false"
      @hosts="emit('hosts', $event)"
      @left="emit('left')"
    >
      <template v-if="$slots.danger" #default><slot name="danger" /></template>
    </EpisodeDetailsCard>
    <template v-else>
      <div class="top">
        <div class="cover ep-cover">
          <img
            v-if="cover"
            :src="cover"
            :srcset="coverSrcset"
            sizes="140px"
            :alt="`Cover of ${showName}`"
          />
          <BoardIcon v-else name="image" :size="40" />
        </div>
        <div class="text">
          <div class="when-row">
            <p class="when">{{ when }}</p>
            <span :class="['pill', 'status-banner', pill.tone]"
              ><span class="dot" aria-hidden="true"></span>{{ pill.text }}</span
            >
          </div>
          <h1 class="title">{{ show.title }}</h1>
          <p v-if="description" class="desc">{{ description }}</p>
          <div class="meta">
            <span v-if="hostCount" class="hosts"
              ><BoardIcon :name="hostCount > 1 ? 'users' : 'user'" :size="16" /><template
                v-if="canEdit"
                >{{ hostCount > 1 ? 'Hosts' : 'Host' }}: {{ hostsText }}</template
              ><span v-else class="host-names"
                ><template v-for="(group, g) in hostNames" :key="g"
                  ><span v-if="g"> · </span
                  ><template v-for="(name, i) in group" :key="name"
                    ><span v-if="i">, </span
                    ><router-link :to="profilePath(name, auth.user?.username)" class="host-link"
                      ><span v-if="!g && !i" class="host-label">{{
                        hostCount > 1 ? 'Hosts' : 'Host'
                      }}</span
                      ><span>{{ name }}</span></router-link
                    ></template
                  ></template
                ></span
              ></span
            >
            <span class="mode-text"><BoardIcon name="mic" :size="16" />{{ mode }}</span>
          </div>
          <!-- Small and quiet under the hosts; opens the Reruns view (flow rev 141) -->
          <button
            v-if="rerunsRow"
            type="button"
            :class="['reruns', { sel: rerunsOpen }]"
            aria-label="Replays"
            :aria-describedby="`ep-reruns-${show.id}`"
            :aria-expanded="!!rerunsOpen"
            @click="emit('reruns')"
          >
            <BoardIcon name="repeat" :size="14" /><span>Replays</span>
            <span :id="`ep-reruns-${show.id}`" class="rr-list"
              ><span
                v-for="p in rerunsRow.parts"
                :key="p.text"
                :class="['rr-badge', { aired: p.aired, missed: p.missed }]"
                ><BoardIcon v-if="p.aired" name="check" :size="12" />{{ p.text }}</span
              >{{ rerunsRow.note }}</span
            >
          </button>
        </div>
        <!-- Edit (or Read only), then the Instagram box (flow rev 73) -->
        <div class="side">
          <BaseButton v-if="canEdit" variant="secondary" class="edit" @click="editing = true">
            <EpisodeIcon name="edit" />Edit
          </BaseButton>
          <span v-else class="read-only"
            ><BoardIcon name="eye" :size="16" />Read only · only its hosts can edit</span
          >
          <slot name="side" />
        </div>
      </div>
    </template>
  </section>
</template>

<style scoped>
.ep-head {
  position: relative;
  border: 1px solid #2a2a42;
  border-radius: var(--radius-xl);
  background: var(--color-surface);
}

/* No clipping: the form's Add to calendar menu may hang below the card. */
.ep-head.editing {
  border: 2px solid var(--color-primary);
}

.top {
  display: flex;
  flex-wrap: wrap;
  align-items: flex-start;
  gap: 20px 28px;
  padding: var(--spacing-lg);
}

.ep-cover {
  width: 140px;
  height: 140px;
}

/* Right-aligned, also when it wraps below the text. */
.side {
  display: flex;
  flex-direction: column;
  align-items: flex-end;
  gap: 16px;
  margin-left: auto;
}

.text {
  flex: 1 1 380px;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.when-row {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px 14px;
}

.when {
  margin: 0;
  font: 700 15px var(--font-family);
  color: #d0d0dc;
}

.title {
  margin: 0;
  overflow-wrap: anywhere;
  font: 700 2.5rem/1.08 var(--font-family);
  color: #fff;
}

.desc {
  margin: 0;
  font-size: var(--font-size-md);
  color: #c8c8d4;
}

.meta {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px 12px;
  margin-top: 4px;
}

/* The status as a small pill on the date line. */
.when-row .status-banner {
  display: inline-flex;
  flex-wrap: nowrap;
  gap: 6px;
  padding: 3px 10px;
  border: 1px solid #3478f6;
  border-radius: 999px;
  background: rgba(52, 120, 246, 0.18);
  color: #a3c4ff;
  font: 700 11px/1.2 var(--font-ui);
  letter-spacing: 0.06em;
  text-transform: uppercase;
}

.when-row .status-banner.live {
  border-color: #ef4444;
  background: rgba(239, 68, 68, 0.18);
  color: #ffb3ab;
}

.when-row .status-banner.warn {
  border-color: #f59e0b;
  background: rgba(245, 158, 11, 0.16);
  color: #fbbf24;
}

/* Status colors as on the Dashboard and the Show page: waiting blue, upcoming gray. */
.when-row .status-banner.wait {
  border-color: var(--color-waiting);
  background: var(--color-waiting-bg);
  color: var(--color-waiting-text);
}

.when-row .status-banner.idle {
  border-color: #8e8e93;
  background: rgba(142, 142, 147, 0.2);
  color: #b8b8c0;
}

.when-row .status-banner.idle .dot {
  background: #8e8e93;
}

.when-row .status-banner.ok {
  border-color: #34c759;
  background: rgba(52, 199, 89, 0.16);
  color: #6ee79a;
}

.hosts,
.mode-text {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  font-weight: 600;
  color: #d0d0dc;
}

/* The label is part of the first link, so the row reads "Host | jonas"; the
   colon is decoration. */
.host-label::after {
  content: ': ';
  white-space: pre;
}

.host-link {
  color: inherit;
  text-decoration: none;
}

.host-link:hover {
  color: var(--color-primary);
  text-decoration: underline;
}

.hosts svg,
.mode-text svg,
.read-only svg {
  color: #a0a0b4;
}

/* The reruns line: small and quiet, a button that opens the Reruns view. */
.reruns {
  display: inline-flex;
  flex-wrap: wrap;
  align-items: center;
  align-self: flex-start;
  gap: 6px;
  min-height: 44px;
  margin: 0 0 0 -8px;
  padding: 4px 8px;
  border: 0;
  border-radius: var(--radius-lg);
  background: none;
  color: #a0a0b4;
  font: 600 12px var(--font-ui);
  text-align: left;
  cursor: pointer;
}

.reruns:hover,
.reruns.sel {
  background: #1d1d3a;
  color: #d0d0dc;
}

.reruns:focus-visible {
  outline: 3px solid #fff;
  outline-offset: 2px;
}

.rr-list {
  display: inline-flex;
  flex-wrap: wrap;
  gap: 6px;
}

.rr-badge {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  height: 22px;
  padding: 0 8px;
  border: 1px solid #34344c;
  border-radius: 11px;
  color: #c8c8d4;
  white-space: nowrap;
}

.rr-badge.aired {
  border-style: dashed;
  color: #8a8aa0;
}

.rr-badge.missed {
  color: var(--color-warning);
}

.read-only {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  color: #a0a0b4;
  font-size: var(--font-size-sm);
  font-weight: 600;
}

@media (max-width: 640px) {
  .top {
    gap: 12px 14px;
    padding: var(--spacing-md);
  }

  .ep-cover {
    width: 88px;
    height: 88px;
  }

  .text {
    flex-basis: 0;
    flex-grow: 1;
    min-width: 160px;
  }

  .when {
    font-size: 13px;
  }

  .title {
    font-size: 1.625rem;
  }

  .side {
    align-items: stretch;
    width: 100%;
  }

  .edit {
    width: 100%;
  }
}
</style>

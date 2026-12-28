<script setup lang="ts">
import { computed } from 'vue';
import type { RerunBrief } from '../api';
import { episodeDay, type SoundcloudState } from '../episodeRow';
import { rerunLine } from '../reruns';
import BoardIcon from './BoardIcon.vue';
import ShowCover from './dashboard/ShowCover.vue';
import EpisodeIcon from './episode/EpisodeIcon.vue';

// One episode row of the Dashboard's Episodes card and the Show page's Past
// episodes (flow rev 100): a block with the date and time, the episode's own
// cover (else the Show's, flow rev 154) at full row height, the title with its
// mode icon in front (Book Slot's icons) and a Yours tag, the hosts under it;
// on the right the SoundCloud state.
// Rows the viewer may manage are white with a chevron; the others are gray
// and open the episode read-only (eye icon). The default slot adds items
// before that icon. Its styles need an `.episodes-card` ancestor.
// Row text stays "18.10. · 12:00–14:00 · Live · Brunchtime · Yours · lena | Upcoming".
// Under the hosts the rerun line (flow rev 124), none without reruns.

const props = defineProps<{
  to: string;
  /** "YYYY-MM-DD" */
  date: string;
  time: string | null;
  coverUrl?: string | null;
  coverSrcset?: string | null;
  mode: 'live' | 'prerecorded';
  modeLabel: string;
  title: string;
  /** No hosts line without them. */
  hosts?: string[];
  soundcloud: SoundcloudState;
  readOnly: boolean;
  /** The viewer hosts it: a Yours tag after the title. */
  yours?: boolean;
  reruns?: RerunBrief[];
}>();

/** More hosts than this read "phil, robi, richard +2". */
const HOSTS_SHOWN = 3;

/** What the row shows next to the SoundCloud icon, and the words for screen readers. */
const SOUNDCLOUD: Record<SoundcloudState, readonly [string, string]> = {
  none: ['Not uploaded', ' to SoundCloud'],
  private: ['Private', ' on SoundCloud'],
  public: ['Public', ' on SoundCloud'],
  upcoming: ['Upcoming', ''],
};

/** "18.10." from "So 18.10.": the block has no room for the weekday. */
const dayMonth = computed(() => episodeDay(props.date).split(' ')[1]);
const hostNames = computed(() => (props.hosts ?? []).slice(0, HOSTS_SHOWN).join(', '));
const moreHosts = computed(() => Math.max(0, (props.hosts?.length ?? 0) - HOSTS_SHOWN));
const soundcloudText = computed(() => SOUNDCLOUD[props.soundcloud]);
const reruns = computed(() => rerunLine(props.reruns));
</script>

<template>
  <router-link :to="to" :class="['board-row', { mine: !readOnly, 'no-hosts': !hosts?.length }]">
    <span class="row-main">
      <span class="row-date"
        ><b>{{ dayMonth }}</b
        ><template v-if="time"
          ><span class="sep"> · </span><small>{{ time }}</small></template
        ></span
      >
      <span class="row-cover">
        <ShowCover :url="coverUrl" :srcset="coverSrcset" sizes="88px" />
      </span>
      <span class="row-body">
        <span class="row-line"
          ><BoardIcon :name="mode === 'live' ? 'live' : 'cassette'" /><span class="sep">
            · {{ modeLabel }} · </span
          ><span class="row-title">{{ title }}</span
          ><span v-if="yours" class="yours"><span class="sep"> · </span>Yours</span></span
        >
        <span v-if="hosts?.length" class="row-host" :title="hosts.join(', ')"
          ><span class="sep"> · </span>{{ hostNames
          }}<span v-if="moreHosts" class="more"> +{{ moreHosts }}</span></span
        >
        <span v-if="reruns" class="row-reruns"
          ><span class="sep"> · </span><BoardIcon name="repeat" :size="14" />{{ reruns.lead
          }}<template v-for="(p, i) in reruns.parts" :key="i"
            >{{ i ? ' · ' : ' ' }}<span :class="{ missed: p.missed }">{{ p.text }}</span></template
          ></span
        >
      </span>
    </span>
    <span class="row-tags">
      <span :class="['sc-state', `sc-${soundcloud}`]"
        ><EpisodeIcon name="soundcloud" :size="16" />{{ soundcloudText[0]
        }}<span v-if="soundcloudText[1]" class="sep">{{ soundcloudText[1] }}</span></span
      >
    </span>
    <slot />
    <BoardIcon
      :name="readOnly ? 'eye' : 'chevron'"
      :class="['row-icon', { 'read-only': readOnly }]"
    />
  </router-link>
</template>

<style scoped>
/* Flush to the card's left edge: the date block and the cover start the row. */
.host-page .episodes-card .board-row {
  --row-h: 88px;
  /* Mode icon (18px) and its gap: the hosts line starts under the Show name. */
  --line-indent: 28px;
  height: 100%;
  flex-wrap: nowrap;
  gap: 16px;
  padding: 0 var(--spacing-md) 0 0;
  border: 0;
  border-radius: 0;
  background: transparent;
}

.host-page .episodes-card a.board-row:hover {
  background: #151530;
}

.host-page .episodes-card .row-main {
  align-self: stretch;
  gap: 0;
}

/* The date big, the time under it, in the card's own dark color. */
.row-date {
  flex: none;
  align-self: stretch;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 5px;
  width: var(--row-h);
  box-sizing: border-box;
  border-right: 1px solid #2a2a42;
  background: var(--color-surface);
  color: #fff;
  font-family: var(--font-family);
  line-height: 1;
}

.row-date b {
  font-size: 18px;
}

.row-date small {
  font-size: 11px;
  font-weight: 700;
  white-space: nowrap;
}

/* Right after the date block, at full row height. */
.row-cover {
  flex: none;
  align-self: center;
  width: var(--row-h);
  height: var(--row-h);
}

.row-cover .cover {
  width: 100%;
  height: 100%;
  border-radius: 0;
}

.host-page .episodes-card .row-body {
  flex-direction: column;
  flex-wrap: nowrap;
  align-items: stretch;
  gap: 4px;
  margin-left: 16px;
}

.row-line {
  display: flex;
  align-items: center;
  gap: 10px;
  min-width: 0;
  color: #a0a0b4;
}

.row-line svg {
  flex: none;
}

.host-page .episodes-card .row-title {
  overflow: hidden;
  font-size: 18px;
  color: #d0d0dc;
  white-space: nowrap;
  text-overflow: ellipsis;
}

/* The host's own episode: a yellow outline, not a filled (next step) yellow. */
.yours {
  flex: none;
  padding: 2px 8px;
  border: 1px solid var(--color-primary);
  border-radius: 6px;
  color: var(--color-primary);
  font:
    700 11px system-ui,
    sans-serif;
  letter-spacing: 0.04em;
  text-transform: uppercase;
}

.host-page .episodes-card .row-host {
  overflow: hidden;
  padding-left: var(--line-indent);
  font-weight: 400;
  white-space: nowrap;
  text-overflow: ellipsis;
}

.row-reruns {
  display: flex;
  align-items: center;
  min-width: 0;
  overflow: hidden;
  color: #a0a0b4;
  font-size: 13px;
  white-space: pre;
  text-overflow: ellipsis;
}

.row-reruns svg {
  flex: none;
  width: 18px;
  margin-right: 10px;
}

.row-reruns .missed {
  color: var(--color-warning);
}

.row-host .more {
  color: #8e8ea4;
}

/* Priority colors: rows the viewer manages white, others gray. */
.host-page .episodes-card .board-row.mine .row-line,
.host-page .episodes-card .board-row.mine .row-title,
.host-page .episodes-card .board-row.mine .row-host,
.host-page .episodes-card .row-icon {
  color: #fff;
}

.host-page .episodes-card .row-icon.read-only {
  color: #8e8ea4;
}

.host-page .episodes-card .row-tags {
  flex-direction: column;
  flex-wrap: nowrap;
  align-items: flex-end;
  gap: 6px;
}

/* SoundCloud: not uploaded red, private blue, public green, upcoming gray. */
.sc-state {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  font: 700 11px var(--font-family);
  letter-spacing: 0.08em;
  text-transform: uppercase;
  white-space: nowrap;
}

.sc-none {
  color: var(--color-error);
}

.sc-private {
  color: var(--color-waiting-text);
}

.sc-public {
  color: var(--color-success);
}

.sc-upcoming {
  color: #b0b0c4;
}

@media (max-width: 640px) {
  /* A smaller date block and cover. One grid for the whole row, so the name
     keeps its width: Yours goes before the hosts, the SoundCloud state under them. */
  .host-page .episodes-card .board-row {
    --row-h: 72px;
    display: grid;
    grid-template-columns: 60px var(--row-h) 12px 18px 10px auto minmax(0, 1fr) auto;
    grid-template-rows: auto auto auto auto;
    grid-template-areas:
      'date cover . mode . title title icon'
      'date cover . . . yours host icon'
      'date cover . . . reruns reruns icon'
      'date cover . . . tags tags icon';
    align-content: center;
    column-gap: 0;
    row-gap: 3px;
    padding-right: 12px;
  }

  /* Their parts join the row's grid. */
  .host-page .episodes-card .row-main,
  .host-page .episodes-card .row-body,
  .row-line {
    display: contents;
  }

  .row-date {
    grid-area: date;
    width: 60px;
  }

  .row-date b {
    font-size: 13px;
  }

  .row-date small {
    font-size: 10px;
    white-space: normal;
    text-align: center;
  }

  .row-cover {
    grid-area: cover;
  }

  .row-line svg {
    grid-area: mode;
    align-self: center;
  }

  .host-page .episodes-card .row-title {
    grid-area: title;
    font-size: 16px;
  }

  .yours {
    grid-area: yours;
    justify-self: start;
    margin-right: 8px;
  }

  .host-page .episodes-card .row-host {
    grid-area: host;
    padding-left: 0;
  }

  .row-reruns {
    grid-area: reruns;
    font-size: 12px;
  }

  .row-reruns svg {
    display: none;
  }

  .host-page .episodes-card .row-tags {
    grid-area: tags;
    align-self: center;
    align-items: flex-start;
    margin-left: 0;
  }

  .host-page .episodes-card .row-icon {
    grid-area: icon;
    align-self: center;
    margin-left: 8px;
  }

  /* No hosts line: the name and the SoundCloud state meet in the middle. */
  .host-page .episodes-card .board-row.no-hosts {
    grid-template-rows: 1fr auto 1fr;
    grid-template-areas:
      'date cover . mode . title title icon'
      'date cover . . . reruns reruns icon'
      'date cover . . . tags tags icon';
  }

  .host-page .episodes-card .no-hosts .row-line svg,
  .host-page .episodes-card .no-hosts .row-title {
    align-self: end;
  }

  .host-page .episodes-card .no-hosts .row-tags {
    align-self: start;
  }
}
</style>

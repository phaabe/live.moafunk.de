<script setup lang="ts">
import { computed, onMounted, ref, useId } from 'vue';
import { BaseButton } from '@shared/components';
import { hostsApi, type HostAccount, type SeriesHost } from '../api';
import { searchHosts } from '../hostSearch';
import { useAuthStore } from '../stores/auth';
import ChipCombobox from './ChipCombobox.vue';
import HostAvatar from './HostAvatar.vue';
import { episodeHostsText, hostGroups } from './show-page/showPage';

// The Hosts of a Show or of one episode in edit mode (#1047). Who manages
// the list adds a host account at once (no invite, no mail) and removes a
// co-host (asks once). A co-host sees the names as text and may leave.
// Show: a Hosts field like Description, the hosts as chips (photo, name, ×)
// with a search to add one. Episode: one Hosts row, a × after each episode
// co-host, and an Add host search. Without a target (New Show, not saved
// yet) the changes stay in the list; the page saves them.

const props = defineProps<{
  /** A Show by slug, or one episode by id; none for a Show not saved yet. */
  target?: { slug: string } | { showId: number };
  hosts: SeriesHost[];
  /** May add and remove: the Show's owner; for an episode, its Show's hosts. */
  manage: boolean;
}>();
const emit = defineEmits<{ changed: [hosts: SeriesHost[]]; left: [] }>();

const auth = useAuthStore();
const labelId = useId();
const accounts = ref<HostAccount[]>([]);
const busy = ref(false);
const error = ref<string | null>(null);

const isEpisode = computed(() => !!props.target && 'showId' in props.target);
/** Who a manager may remove: the Show's co-hosts, or the episode's own co-hosts. */
const removable = (h: SeriesHost) =>
  props.manage && h.role === (isEpisode.value ? 'episode' : 'cohost');
const me = computed(() => props.hosts.find((h) => h.user_id === auth.user?.id));
const canLeave = computed(
  () => !props.manage && !!me.value && me.value.role === (isEpisode.value ? 'episode' : 'cohost')
);
const choices = computed(() =>
  accounts.value.filter((a) => !props.hosts.some((h) => h.user_id === a.id))
);
const text = ref('');
const matches = computed(() => searchHosts(choices.value, text.value));
const empty = computed(() => (text.value.trim() ? 'No matching hosts' : 'No other hosts'));
const accountKey = (a: HostAccount) => a.id;
const hostName = (h: SeriesHost) => h.username;
const groups = computed(() => hostGroups(props.hosts));
const names = computed(() =>
  isEpisode.value ? episodeHostsText(props.hosts) : props.hosts.map((h) => h.username).join(', ')
);

onMounted(async () => {
  if (!props.manage) return;
  try {
    accounts.value = await hostsApi.list();
  } catch (e) {
    error.value = e instanceof Error ? e.message : 'Could not load the hosts';
  }
});

async function run(change: () => Promise<SeriesHost[]>): Promise<SeriesHost[] | null> {
  busy.value = true;
  error.value = null;
  try {
    return await change();
  } catch (e) {
    error.value = e instanceof Error ? e.message : 'Could not change the hosts';
    return null;
  } finally {
    busy.value = false;
  }
}

function add(a: HostAccount) {
  const t = props.target;
  if (!t) {
    const cohost = { user_id: a.id, username: a.username, photo_srcset: a.photo_srcset };
    return Promise.resolve([...props.hosts, { ...cohost, role: 'cohost' as const }]);
  }
  return 'slug' in t ? hostsApi.addToSeries(t.slug, a.id) : hostsApi.addToEpisode(t.showId, a.id);
}
function remove(id: number) {
  const t = props.target;
  if (!t) return Promise.resolve(props.hosts.filter((h) => h.user_id !== id));
  return 'slug' in t
    ? hostsApi.removeFromSeries(t.slug, id)
    : hostsApi.removeFromEpisode(t.showId, id);
}

async function addHost(a: HostAccount) {
  const hosts = await run(() => add(a));
  if (hosts) emit('changed', hosts);
}

async function removeHost(h: SeriesHost) {
  if (props.target && !window.confirm(`Remove ${h.username} as co-host?`)) return;
  const hosts = await run(() => remove(h.user_id));
  if (hosts) emit('changed', hosts);
}

async function leave() {
  const what = isEpisode.value ? 'episode' : 'show';
  if (!me.value || !window.confirm(`Leave this ${what}?`)) return;
  const id = me.value.user_id;
  if (await run(() => remove(id))) emit('left');
}
</script>

<template>
  <div :class="['hosts-field', isEpisode ? 'episode' : 'field']">
    <template v-if="isEpisode">
      <dl class="hosts-row">
        <div>
          <dt>Hosts</dt>
          <dd>
            <template v-for="(group, g) in groups" :key="g"
              >{{ g ? ' · ' : ''
              }}<template v-for="(h, i) in group" :key="h.user_id"
                >{{ i ? ', ' : ''
                }}<span class="name"
                  >{{ h.username
                  }}<button
                    v-if="removable(h)"
                    type="button"
                    class="x"
                    :aria-label="`Remove ${h.username}`"
                    :disabled="busy"
                    @click="removeHost(h)"
                  >
                    ×
                  </button></span
                ></template
              ></template
            >
          </dd>
        </div>
      </dl>
      <div v-if="manage" class="field add">
        <span :id="labelId" class="label">Add host</span>
        <ChipCombobox
          v-model:text="text"
          :matches="matches"
          :option-key="accountKey"
          :chip-name="hostName"
          :empty="empty"
          :busy="busy"
          :labelledby="labelId"
          list-label="Host accounts"
          placeholder="Search hosts…"
          @pick="addHost"
        >
          <template #option="{ option }">
            <HostAvatar :name="option.username" :srcset="option.photo_srcset" :size="28" />
            <span>{{ option.username }}</span>
          </template>
        </ChipCombobox>
      </div>
    </template>

    <template v-else>
      <span :id="labelId" class="label">Hosts</span>
      <ChipCombobox
        v-if="manage"
        v-model:text="text"
        :chips="hosts"
        :chip-name="hostName"
        :removable="removable"
        :matches="matches"
        :option-key="accountKey"
        :empty="empty"
        :busy="busy"
        :labelledby="labelId"
        list-label="Host accounts"
        placeholder="Add host…"
        @pick="addHost"
        @remove="removeHost"
      >
        <template #chip="{ chip }">
          <HostAvatar :name="chip.username" :srcset="chip.photo_srcset" :size="22" />
        </template>
        <template #option="{ option }">
          <HostAvatar :name="option.username" :srcset="option.photo_srcset" :size="28" />
          <span>{{ option.username }}</span>
        </template>
      </ChipCombobox>
      <p v-else class="names">{{ names }}</p>
    </template>

    <BaseButton v-if="canLeave" variant="secondary" :disabled="busy" @click="leave">{{
      isEpisode ? 'Leave episode' : 'Leave show'
    }}</BaseButton>
    <p v-if="error" class="field-error" role="alert">{{ error }}</p>
  </div>
</template>

<style scoped>
/* Show: a field like Description, the label above the chips. */
.hosts-field {
  display: flex;
  flex-direction: column;
  gap: var(--spacing-xs);
  flex-basis: 100%;
  min-width: 0;
}

.hosts-field.episode {
  flex-direction: row;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px 12px;
}

.hosts-field > .base-button {
  align-self: flex-start;
}

.label {
  font-size: var(--font-size-sm);
  color: var(--color-text-muted);
}

.add {
  display: flex;
  flex-direction: column;
  gap: var(--spacing-xs);
  flex: 1 1 100%;
}

.names {
  margin: 0;
  font-weight: 700;
}

.hosts-row {
  margin: 0;
}

.hosts-row > div {
  display: flex;
  flex-wrap: wrap;
  align-items: baseline;
  gap: 4px 10px;
}

.hosts-row dt {
  color: #a0a0b4;
}

.hosts-row dd {
  margin: 0;
  font-weight: 700;
  color: #d0d0dc;
}

.x {
  min-width: 32px;
  min-height: 32px;
  margin-left: 2px;
  border: 0;
  background: none;
  color: #a0a0b4;
  font: inherit;
  cursor: pointer;
}

.x:hover,
.x:focus-visible {
  color: var(--color-text, #fff);
}
</style>

<script setup lang="ts">
import { onMounted, ref } from 'vue';
import { hostsApi, type HostAccount } from '../../api';
import BoardIcon from '../BoardIcon.vue';
import HostAvatar from '../HostAvatar.vue';
import { profilePath } from '../show-page/showPage';

// Dashboard card "Hosts": every host and admin with a photo. Each opens the
// profile; the own name opens /profile. Replaced the Chalkboard.
const props = defineProps<{ username: string | undefined }>();

const people = ref<HostAccount[]>([]);
const loaded = ref(false);
const loadError = ref<string | null>(null);

onMounted(async () => {
  try {
    people.value = await hostsApi.list({ admins: true });
  } catch (e) {
    console.error('Failed to load the hosts:', e);
    loadError.value = 'Could not load the hosts.';
  } finally {
    loaded.value = true;
  }
});
</script>

<template>
  <section class="board-card hosts-card">
    <div class="board-card-head">
      <h2 class="board-card-title"><BoardIcon name="user" />Hosts</h2>
      <span v-if="people.length" class="hosts-count">{{ people.length }}</span>
    </div>
    <div class="hosts-body">
      <p v-if="loadError" class="hosts-empty field-error" role="alert">{{ loadError }}</p>
      <p v-else-if="loaded && !people.length" class="hosts-empty">No hosts yet.</p>
      <ul v-if="people.length" class="hosts-list">
        <li v-for="p in people" :key="p.id">
          <router-link
            :to="profilePath(p.username, props.username)"
            :class="['hosts-row', { mine: p.username === props.username }]"
          >
            <HostAvatar :name="p.username" :srcset="p.photo_srcset" :size="36" />
            <span class="hosts-name">{{ p.username }}</span>
          </router-link>
        </li>
      </ul>
    </div>
  </section>
</template>

<style scoped>
.hosts-card {
  display: flex;
  flex-direction: column;
  width: 100%;
  min-width: 0;
}

.hosts-count {
  margin-left: auto;
  font: 600 12px var(--font-ui);
  color: #a0a0b4;
}

/* Beside the episodes the list fills the card's height and scrolls; it never
   makes the column taller. */
.hosts-body {
  flex: 1 1 0;
  min-height: 240px;
  overflow-y: auto;
  padding: 6px 0;
}

.hosts-empty {
  margin: 0;
  padding: 14px 16px;
  color: #a0a0b4;
}

.hosts-list {
  list-style: none;
  margin: 0;
  padding: 0;
}

.hosts-row {
  display: flex;
  align-items: center;
  gap: 12px;
  min-height: 44px;
  padding: 4px 16px;
  color: #fff;
  text-decoration: none;
}

.hosts-row:hover,
.hosts-row:focus-visible {
  background: var(--color-surface-alt);
}

.hosts-name {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-weight: 600;
}

.hosts-row.mine .hosts-name::after {
  content: ' · you';
  font-weight: 400;
  color: #a0a0b4;
}
</style>

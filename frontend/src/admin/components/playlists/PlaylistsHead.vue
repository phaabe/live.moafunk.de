<script setup lang="ts">
// The top of the three Playlists pages: the title, what the page is for and the tabs.
defineProps<{ text: string }>();

const TABS = [
  { name: 'playlists', label: 'Playlists' },
  { name: 'playlist-week', label: 'Week plan' },
  { name: 'playlist-jingles', label: 'Jingles' },
];
</script>

<template>
  <header class="pl-head">
    <div>
      <h1 class="page-title">Playlists</h1>
      <p class="pl-text">{{ text }}</p>
    </div>
    <nav class="pl-tabs" aria-label="Parts of Playlists" data-tour="pl-tabs">
      <router-link v-for="t in TABS" :key="t.name" :to="{ name: t.name }">{{
        t.label
      }}</router-link>
    </nav>
  </header>
</template>

<style scoped>
.pl-head {
  display: flex;
  flex-wrap: wrap;
  align-items: flex-end;
  justify-content: space-between;
  gap: 14px 24px;
}

.pl-head .pl-text {
  margin-top: 6px;
}

.pl-tabs {
  display: flex;
  gap: 4px;
  padding: 4px;
  border: 1px solid #34344c;
  border-radius: 10px;
  background: #06060f;
}

.pl-tabs a {
  flex: 1 0 auto;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  height: 44px;
  padding: 0 14px;
  border-radius: 7px;
  color: #a8a8bc;
  font-weight: 700;
  text-decoration: none;
  white-space: nowrap;
}

.pl-tabs a:hover {
  color: #fff;
}

.pl-tabs a.router-link-exact-active {
  background: #1d1d36;
  box-shadow: inset 0 0 0 1px var(--color-primary);
  color: var(--color-primary);
}

@media (max-width: 640px) {
  .pl-tabs {
    width: 100%;
  }
}
</style>

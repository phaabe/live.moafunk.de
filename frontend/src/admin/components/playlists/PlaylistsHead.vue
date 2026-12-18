<script setup lang="ts">
// The top of the Playlists pages (rev 127): the tabs. The heading is for
// screen readers only, as on the Schedule.

const TABS = [
  { name: 'playlists', label: 'Playlists' },
  { name: 'playlist-jingles', label: 'Jingles' },
];
</script>

<template>
  <header class="pl-head">
    <h1 class="sr-only">Playlists</h1>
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
  justify-content: flex-end;
}

.sr-only {
  position: absolute;
  width: 1px;
  height: 1px;
  overflow: hidden;
  clip: rect(0 0 0 0);
  white-space: nowrap;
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

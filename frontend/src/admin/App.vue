<script setup lang="ts">
import { computed, onUnmounted } from 'vue';
import { useRoute } from 'vue-router';
import { authApi } from './api';
import { pageKey } from './pageKey';
import { useAuthStore } from './stores/auth';
import { NavBar } from '@shared/components';
import FlashToast from './components/FlashToast.vue';
import BrowserWarning from './components/BrowserWarning.vue';
import OnAirBar from './components/live-panel/OnAirBar.vue';
import TourOverlay from './tour/TourOverlay.vue';

const route = useRoute();
const authStore = useAuthStore();

const showNav = computed(
  () => authStore.isAuthenticated && route.name !== 'login' && !route.meta.bare
);

// Once a minute, so the Dashboard's Hosts card shows this user online. A
// missed check-in only greys the dot, so its errors are ignored.
const checkIn = setInterval(() => {
  if (authStore.isAuthenticated) authApi.checkIn().catch(() => undefined);
}, 60_000);
onUnmounted(() => clearInterval(checkIn));
</script>

<template>
  <div class="admin-app">
    <!-- The on-air bar sticks with the nav bar: a warning stays in sight on a long page. -->
    <div v-if="showNav" class="shell-top">
      <NavBar />
      <OnAirBar />
    </div>
    <BrowserWarning v-if="showNav" />
    <main class="main-content">
      <router-view v-slot="{ Component, route }">
        <keep-alive :include="['ShowDetailPage']">
          <component :is="Component" :key="pageKey(route)" />
        </keep-alive>
      </router-view>
    </main>
    <TourOverlay />
    <FlashToast />
  </div>
</template>

<style scoped>
.shell-top {
  position: sticky;
  top: 0;
  z-index: var(--z-dropdown);
}

.main-content {
  max-width: var(--page-lane);
  margin: 0 auto;
  padding: var(--spacing-lg);
  /* Room for the Now playing bar, so it hides nothing at the end of a page. */
  padding-bottom: calc(var(--spacing-lg) + var(--now-bar-h, 0px));
}
</style>

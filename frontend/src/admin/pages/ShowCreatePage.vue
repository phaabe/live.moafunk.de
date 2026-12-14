<script setup lang="ts">
import { computed, defineAsyncComponent } from 'vue';
import { useAuthStore } from '../stores/auth';

// /shows/new: hosts and admins create a Show (series) on the flow's New Show
// screen. Guests keep today's ShowWizard.
const NewShowPage = defineAsyncComponent(() => import('./NewShowPage.vue'));
const ShowWizard = defineAsyncComponent(() => import('./ShowWizard.vue'));

const auth = useAuthStore();
const isGuest = computed(() => auth.user?.role === 'guest');
</script>

<template>
  <ShowWizard v-if="isGuest" />
  <NewShowPage v-else />
</template>

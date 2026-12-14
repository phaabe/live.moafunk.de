<script setup lang="ts">
import { computed, onMounted } from 'vue';
import { useRoute, useRouter } from 'vue-router';
import { useHostFlow, type FlowStep } from '@admin/composables';

const route = useRoute();
const router = useRouter();
const flow = useHostFlow();

// Dynamic steps based on which branch the user is on
const progressSteps = computed<{ key: FlowStep; label: string; route: string }[]>(() => {
  // Default / prerecorded branch. Live episodes have no step bar: the
  // Studio and On Air are one screen each in the flow.
  return [
    { key: 'upload', label: 'Upload', route: '/stream/upload' },
    { key: 'confirm', label: 'Confirm', route: '/stream/confirm' },
    { key: 'on-air', label: 'On Air', route: '/stream/on-air' },
  ];
});

const currentStepIndex = computed(() => {
  // Match by current route path for accuracy
  const path = route.path;
  const idx = progressSteps.value.findIndex((s) => s.route === path);
  if (idx >= 0) return idx;
  // Fallback: match by flow step key
  return progressSteps.value.findIndex((s) => s.key === flow.currentStep.value);
});

// Only show the step progress bar on the actual flow-step routes — never on the
// show-select / not-assigned landing pages (currentStep is derived from show
// state, so it can read "upload" even while we're still on /stream/select).
const STEP_ROUTES = ['/stream/upload', '/stream/confirm', '/stream/live', '/stream/on-air'];
/** The live Studio and On Air have no progress bar and use the wide host layout. */
const wide = computed(
  () => !showProgressBar.value && ['/stream/live', '/stream/on-air'].includes(route.path)
);

const showProgressBar = computed(
  () =>
    flow.assigned.value &&
    flow.uploadMode.value !== 'live' &&
    route.path !== '/stream/live' &&
    STEP_ROUTES.includes(route.path)
);

onMounted(async () => {
  await flow.fetchMyShow();
});

function navigateToStep(step: FlowStep) {
  if (flow.canNavigateTo(step)) {
    flow.goToStep(step);
    const target = progressSteps.value.find((s) => s.key === step);
    router.push(target?.route ?? `/stream/${step}`);
  }
}
</script>

<template>
  <div class="flow-layout">
    <!-- Progress bar -->
    <div v-if="showProgressBar" class="flow-progress">
      <div class="flow-progress-inner">
        <div
          v-for="(step, index) in progressSteps"
          :key="step.key"
          :class="[
            'flow-step-dot',
            {
              active: step.key === flow.currentStep.value,
              completed: index < currentStepIndex,
              clickable: flow.canNavigateTo(step.key),
            },
          ]"
          @click="navigateToStep(step.key)"
        >
          <div class="dot">
            <span v-if="index < currentStepIndex" class="dot-check">✓</span>
            <span v-else class="dot-number">{{ index + 1 }}</span>
          </div>
          <span class="dot-label">{{ step.label }}</span>
        </div>
        <!-- Connecting lines -->
        <div class="flow-progress-line">
          <div
            class="flow-progress-fill"
            :style="{
              width: `${(Math.max(0, currentStepIndex) / (progressSteps.length - 1)) * 100}%`,
            }"
          />
        </div>
      </div>
    </div>

    <!-- Loading state -->
    <div v-if="flow.loading.value && !flow.loaded.value" class="flow-loading">Loading...</div>

    <!-- Main content -->
    <main v-else :class="['flow-content', { wide }]">
      <router-view />
    </main>
  </div>
</template>

<style scoped>
.flow-layout {
  min-height: 100vh;
  display: flex;
  flex-direction: column;
}

/* Progress bar */
.flow-progress {
  position: fixed;
  top: calc(var(--nav-height, 48px) + var(--spacing-md, 12px));
  left: 0;
  right: 0;
  z-index: calc(var(--z-dropdown) - 10);
  background: var(--color-surface);
  border-bottom: 1px solid var(--color-border);
  border-top: 1px solid var(--color-border);
  padding: var(--spacing-lg) var(--spacing-lg) var(--spacing-xl);
}

.flow-progress-inner {
  max-width: 500px;
  margin: 0 auto;
  display: flex;
  justify-content: space-between;
  position: relative;
}

.flow-progress-line {
  position: absolute;
  top: 16px;
  left: 16px;
  right: 16px;
  height: 2px;
  background: var(--color-border);
  z-index: 0;
}

.flow-progress-fill {
  height: 100%;
  background: var(--color-primary);
  transition: width var(--transition-normal);
}

.flow-step-dot {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: var(--spacing-sm);
  z-index: 1;
  cursor: default;
}

.flow-step-dot.clickable {
  cursor: pointer;
}

.dot {
  width: 32px;
  height: 32px;
  border-radius: var(--radius-full);
  border: 2px solid var(--color-border);
  background: var(--color-surface);
  display: flex;
  align-items: center;
  justify-content: center;
  font-size: var(--font-size-sm);
  font-weight: var(--font-weight-bold);
  color: var(--color-text-muted);
  transition: all var(--transition-fast);
}

.flow-step-dot.active .dot {
  border-color: var(--color-primary);
  background: var(--color-primary);
  color: var(--color-primary-text);
}

.flow-step-dot.completed .dot {
  border-color: var(--color-primary);
  background: var(--color-primary);
  color: var(--color-primary-text);
}

.dot-label {
  font-size: var(--font-size-xs);
  color: var(--color-text-muted);
  white-space: nowrap;
  transition: color var(--transition-fast);
}

.flow-step-dot.active .dot-label {
  color: var(--color-primary);
  font-weight: var(--font-weight-bold);
}

.flow-step-dot.completed .dot-label {
  color: var(--color-text);
}

/* Loading */
.flow-loading {
  flex: 1;
  display: flex;
  align-items: center;
  justify-content: center;
  color: var(--color-text-muted);
  font-size: var(--font-size-lg);
  padding-top: calc(80px + var(--spacing-xl));
}

/* Content */
.flow-content {
  flex: 1;
  max-width: var(--page-narrow);
  width: 100%;
  margin: 0 auto;
  padding: var(--spacing-xl) 0;
  padding-top: calc(80px + var(--spacing-xl));
}

/* Studio and On Air: the full page lane, starting where every page starts. */
.flow-content.wide {
  max-width: none;
  padding-top: 0;
}
</style>

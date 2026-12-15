<script setup lang="ts">
// A host's round profile photo, or the first letter of the name without one.
// The letter is CSS content, so a row still reads "lena | Owner".
const props = withDefaults(defineProps<{ name: string; srcset?: string | null; size?: number }>(), {
  srcset: null,
  size: 32,
});
const box = { width: `${props.size}px`, height: `${props.size}px` };
</script>

<template>
  <img
    v-if="srcset"
    class="host-avatar"
    :style="box"
    :srcset="srcset"
    :sizes="`${size}px`"
    alt=""
  />
  <span
    v-else
    class="host-avatar initial"
    :style="box"
    :data-initial="name.charAt(0).toUpperCase()"
    aria-hidden="true"
  ></span>
</template>

<style scoped>
.host-avatar {
  flex: none;
  border-radius: 50%;
  object-fit: cover;
}

.initial {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  background: var(--color-bg);
  border: 1.5px solid var(--color-primary);
  color: var(--color-primary);
  font-size: 12px;
  font-weight: 700;
}

.initial::before {
  content: attr(data-initial);
}
</style>

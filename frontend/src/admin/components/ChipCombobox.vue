<script setup lang="ts" generic="T, C">
// Chips (an optional picture, the name, × to remove) followed by a search
// field. A click into the field opens the options below it (fixed height,
// scrolls); typing filters them: the parent gets the text and passes the
// `matches`. A pick clears the text and keeps the list open. WAI-ARIA
// editable combobox with list autocomplete: focus stays in the field, arrow
// keys move the active option. Hosts (HostsField) and Instagram handles
// (InstagramField) use it.
import { nextTick, ref, useId, watch } from 'vue';

const props = withDefaults(
  defineProps<{
    /** The options for the typed text, best first. */
    matches: T[];
    optionKey: (option: T) => string | number;
    placeholder: string;
    /** Id of the visible label. */
    labelledby: string;
    /** Name of the options list for screen readers. */
    listLabel: string;
    /** Shown in the list when nothing matches. */
    empty: string;
    chips?: C[];
    /** The chip's text; also its key and in "Remove <name>". */
    chipName: (chip: C) => string;
    removable?: (chip: C) => boolean;
    busy?: boolean;
  }>(),
  { chips: () => [], removable: () => false, busy: false }
);
const emit = defineEmits<{ pick: [option: T]; remove: [chip: C] }>();
defineSlots<{
  /** Before the chip's name, e.g. a photo. */
  chip?(props: { chip: C }): unknown;
  option(props: { option: T }): unknown;
}>();
const text = defineModel<string>('text', { default: '' });

const listId = useId();
const root = ref<HTMLElement | null>(null);
const input = ref<HTMLInputElement | null>(null);
const open = ref(false);
const active = ref(0);

const optionId = (i: number) => `${listId}-${i}`;

watch(
  () => props.matches,
  () => (active.value = 0)
);
watch(active, async (i) => {
  await nextTick();
  document.getElementById(optionId(i))?.scrollIntoView?.({ block: 'nearest' });
});

function choose(option: T) {
  if (props.busy) return;
  text.value = '';
  emit('pick', option);
}

function onKey(e: KeyboardEvent) {
  const n = props.matches.length;
  if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
    e.preventDefault();
    if (!open.value) open.value = true;
    else if (n) active.value = (active.value + (e.key === 'ArrowDown' ? 1 : n - 1)) % n;
  } else if (e.key === 'Enter' && open.value && props.matches[active.value] !== undefined) {
    e.preventDefault();
    choose(props.matches[active.value]);
  } else if (e.key === 'Escape' && open.value) {
    e.preventDefault();
    open.value = false;
  }
}

function onFocusOut(e: FocusEvent) {
  if (!root.value?.contains(e.relatedTarget as Node | null)) open.value = false;
}
</script>

<template>
  <div ref="root" class="chip-combobox" @focusout="onFocusOut">
    <div class="box" @click="input?.focus()">
      <ul v-if="chips.length" class="chips">
        <li v-for="c in chips" :key="chipName(c)" :class="['chip', { bare: !$slots.chip }]">
          <slot name="chip" :chip="c" />
          <span class="chip-name">{{ chipName(c) }}</span>
          <button
            v-if="removable(c)"
            type="button"
            class="x"
            :aria-label="`Remove ${chipName(c)}`"
            :disabled="busy"
            @click.stop="emit('remove', c)"
          >
            ×
          </button>
        </li>
      </ul>
      <input
        ref="input"
        v-model="text"
        type="text"
        class="search"
        role="combobox"
        autocomplete="off"
        aria-autocomplete="list"
        aria-haspopup="listbox"
        :aria-labelledby="labelledby"
        :aria-expanded="open"
        :aria-controls="listId"
        :aria-activedescendant="open && matches.length ? optionId(active) : undefined"
        :placeholder="placeholder"
        @focus="open = true"
        @click="open = true"
        @input="open = true"
        @keydown="onKey"
      />
    </div>
    <ul v-if="open" :id="listId" class="options" role="listbox" :aria-label="listLabel">
      <li
        v-for="(o, i) in matches"
        :id="optionId(i)"
        :key="optionKey(o)"
        role="option"
        :aria-selected="i === active"
        :class="['option', { active: i === active }]"
        @mousedown.prevent
        @mousemove="active = i"
        @click="choose(o)"
      >
        <slot name="option" :option="o" />
      </li>
      <li v-if="!matches.length" class="none" role="presentation">{{ empty }}</li>
    </ul>
  </div>
</template>

<style scoped>
.chip-combobox {
  position: relative;
}

/* Looks like the Description field above it. */
.box {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
  min-height: 44px;
  padding: 6px 8px;
  border: 1px solid var(--color-border-light);
  border-radius: var(--radius-md);
  background-color: var(--color-surface-alt);
  cursor: text;
}

.box:focus-within {
  border-color: var(--color-primary);
}

.chips {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  margin: 0;
  padding: 0;
  list-style: none;
}

.chip {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  height: 30px;
  padding: 0 4px;
  border-radius: var(--radius-full);
  background: var(--color-surface-hover);
  font-size: var(--font-size-sm);
  font-weight: 600;
}

.chip.bare {
  padding-left: 10px;
}

.chip-name {
  padding-right: 4px;
}

.x {
  width: 24px;
  height: 24px;
  margin-left: -4px;
  border: 0;
  border-radius: 50%;
  background: none;
  color: var(--color-text-muted);
  font: inherit;
  line-height: 1;
  cursor: pointer;
}

.x:hover,
.x:focus-visible {
  color: var(--color-text);
  background: rgb(255 255 255 / 10%);
}

.search {
  flex: 1 0 120px;
  min-width: 0;
  padding: 4px;
  border: 0;
  background: none;
  color: var(--color-text);
  font: inherit;
  outline: none;
}

/* About five rows; more scroll. */
.options {
  position: absolute;
  top: calc(100% + 4px);
  left: 0;
  right: 0;
  z-index: 30;
  max-height: 240px;
  overflow-y: auto;
  margin: 0;
  padding: 4px;
  list-style: none;
  border: 1px solid var(--color-border-light);
  border-radius: var(--radius-md);
  background: var(--color-surface-alt);
  box-shadow: 0 10px 28px rgb(0 0 0 / 45%);
}

.option {
  display: flex;
  align-items: center;
  gap: 10px;
  min-height: 44px;
  padding: 4px 8px;
  border-radius: var(--radius-sm);
  font-weight: 700;
  cursor: pointer;
}

.option.active {
  background: var(--color-surface-hover);
}

.none {
  padding: 10px 8px;
  color: var(--color-text-muted);
}
</style>

import { nextTick, ref, type Ref } from 'vue';

/**
 * A form's grey button uses `aria-disabled`, not `disabled`, so it stays
 * clickable. Its click calls `mark()`: the page then shows its field errors
 * (`marked` is true), and the first field with `.has-error` scrolls into view.
 */
export function useMissingFields(root: Ref<HTMLElement | null>) {
  const marked = ref(false);

  async function mark() {
    marked.value = true;
    await nextTick();
    // jsdom has no scrollIntoView.
    root.value
      ?.querySelector('.has-error')
      ?.scrollIntoView?.({ block: 'center', behavior: 'smooth' });
  }

  return { marked, mark };
}

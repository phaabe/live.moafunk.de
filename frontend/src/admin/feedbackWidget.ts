// The BugDrop Feedback widget (injected by vite.config.ts, bottom left) draws its
// own button in an open shadow root. Show that button as a small circle; hover,
// keyboard focus or a drag shows the full button again. If BugDrop renames these
// classes, the full button simply stays.
const COLLAPSED =
  '.bd-trigger.bd-trigger--left:not(:hover):not(:focus-visible):not(.bd-trigger--dragging)';

export const FEEDBACK_CIRCLE_CSS = `
/* Above the Now playing bar: NowPlaying.vue sets --now-bar-h while the bar shows. */
.bd-trigger.bd-trigger--left {
  bottom: calc(20px + var(--now-bar-h, 0px));
}
${COLLAPSED} {
  left: 20px;
  aspect-ratio: 1;
  padding: 0;
  justify-content: center;
  border-radius: 50%;
}
${COLLAPSED} :is(.bd-trigger-label, .bd-trigger-drag-handle) {
  display: none;
}
@media (max-width: 640px) {
  .bd-trigger.bd-trigger--left {
    bottom: calc(16px + var(--now-bar-h, 0px));
  }
  ${COLLAPSED} {
    left: 16px;
  }
}`;

// BugDrop's script is synchronous at the end of <body>, so its host exists before this module runs.
export function collapseFeedbackButton(doc: Document = document): void {
  const root = doc.getElementById('bugdrop-host')?.shadowRoot;
  if (!root) return;
  const style = doc.createElement('style');
  style.textContent = FEEDBACK_CIRCLE_CSS;
  root.appendChild(style);
}

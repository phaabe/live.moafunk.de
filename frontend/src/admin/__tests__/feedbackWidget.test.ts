import { afterEach, describe, expect, it } from 'vitest';
import { collapseFeedbackButton, FEEDBACK_CIRCLE_CSS } from '../feedbackWidget';

// The Feedback widget lives in BugDrop's shadow root; our circle style goes in there.
describe('collapseFeedbackButton', () => {
  afterEach(() => document.getElementById('bugdrop-host')?.remove());

  it('adds the circle style to the BugDrop shadow root', () => {
    const host = document.createElement('div');
    host.id = 'bugdrop-host';
    const root = host.attachShadow({ mode: 'open' });
    document.body.appendChild(host);

    collapseFeedbackButton();

    const style = root.querySelector('style');
    expect(style?.textContent).toBe(FEEDBACK_CIRCLE_CSS);
    expect(FEEDBACK_CIRCLE_CSS).toContain('border-radius: 50%');
    // It sits above the Now playing bar.
    expect(FEEDBACK_CIRCLE_CSS).toContain('bottom: calc(20px + var(--now-bar-h, 0px))');
  });

  it('does nothing when the widget is off', () => {
    expect(() => collapseFeedbackButton()).not.toThrow();
  });
});

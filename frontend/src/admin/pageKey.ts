import type { RouteLocationNormalizedLoaded } from 'vue-router';

/**
 * One page per address. A playlist page removes its own ?add and ?book once it
 * has read them, so its query is not part of the key: else the page starts
 * again without them and Add tracks or the card for a new time never opens.
 */
export const pageKey = (r: RouteLocationNormalizedLoaded) =>
  String(r.name).startsWith('playlist') ? r.path : r.fullPath;

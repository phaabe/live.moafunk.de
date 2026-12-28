import { createRouter, createWebHashHistory, type LocationQuery, type Router } from 'vue-router';
import { useAuthStore } from './stores/auth';
import { hostPage } from './hostPage';
import { isShowEnded } from './showTime';
import { setUnauthorizedHandler, type MyShowInfo } from './api';

// Lazy-loaded route components
const LoginPage = () => import('./pages/LoginPage.vue');
const ShowCreatePage = () => import('./pages/ShowCreatePage.vue');
const ShowDetailPage = () => import('./pages/ShowDetailPage.vue');
const HostEpisodePage = () => import('./pages/HostEpisodePage.vue');
const HostAnnouncePage = () => import('./pages/HostAnnouncePage.vue');
const HostEditRecordingPage = () => import('./pages/HostEditRecordingPage.vue');
const ShowSeriesPage = () => import('./pages/ShowSeriesPage.vue');
const BookSlotPage = () => import('./pages/BookSlotPage.vue');
const UsersPage = () => import('./pages/UsersPage.vue');
const UserEditPage = () => import('./pages/UserEditPage.vue');
const ChangePasswordPage = () => import('./pages/ChangePasswordPage.vue');
const CalendarPage = () => import('./pages/CalendarPage.vue');
const HostDashboardPage = () => import('./pages/HostDashboardPage.vue');
const HostMyShowsPage = () => import('./pages/HostMyShowsPage.vue');
const ConfigPage = () => import('./pages/ConfigPage.vue');

// Host flow pages
const FlowLayout = () => import('./pages/flow/FlowLayout.vue');
const FlowUpload = () => import('./pages/flow/FlowUpload.vue');
const FlowConfirm = () => import('./pages/flow/FlowConfirm.vue');
const FlowLive = () => import('./pages/flow/FlowLive.vue');
const FlowOnAirPage = () => import('./pages/flow/FlowOnAirPage.vue');
const FlowNotAssigned = () => import('./pages/flow/FlowNotAssigned.vue');

/**
 * Guard for the stateful flow steps (upload / confirm / live / on-air). These
 * read the selected show from the `useHostFlow` singleton, which is lost on a
 * hard reload or when the step URL is opened directly. Without a show the page
 * renders blank (no date, frozen countdown, no auto-start). Refetch once; if a
 * show still can't be resolved, bounce through the smart `/stream` redirect.
 */
export async function ensureFlowReady(
  _to: unknown,
  _from: unknown,
  next: (target?: string) => void
): Promise<void> {
  const { useHostFlow } = await import('./composables');
  const flow = useHostFlow();
  if (!flow.show.value) {
    await flow.fetchMyShow();
  }
  if (!flow.show.value) {
    next('/stream');
    return;
  }
  next();
}

/**
 * Hosts and admins upload and book on Book Slot now, so the old upload and
 * confirm steps ("Review & Confirm", "Continue to Waiting Room") send them to
 * their episode. Guests keep the steps.
 */
export async function sendHostToEpisode(
  to: unknown,
  from: unknown,
  next: (target?: string) => void
): Promise<void> {
  if (useAuthStore().user?.role === 'guest') {
    await ensureFlowReady(to, from, next);
    return;
  }
  const { useHostFlow } = await import('./composables');
  const flow = useHostFlow();
  if (!flow.show.value) {
    await flow.fetchMyShow();
  }
  next(flow.show.value ? `/shows/${flow.show.value.id}` : '/shows');
}

type FlowGuardNext = (target?: string | { path: string; query?: LocationQuery }) => void;

/**
 * Select the episode named by `?show=<id>` in the host flow, so a reload of the
 * Studio or On Air keeps it. Without the query the selected show stays.
 * Returns a redirect when the episode is not the user's or none is selected.
 */
async function selectFlowShow(query: LocationQuery): Promise<string | null> {
  const { useHostFlow } = await import('./composables');
  const flow = useHostFlow();
  const wanted = Number(query.show);
  if (Number.isInteger(wanted) && wanted > 0 && flow.showId.value !== wanted) {
    let mine = flow.shows.value.find((s) => s.id === wanted);
    if (!mine) {
      await flow.fetchMyShow();
      mine = flow.shows.value.find((s) => s.id === wanted);
    }
    if (!mine) return `/shows/${wanted}`;
    // The soundcheck result stays: it tests this browser's setup, not the episode.
    // The flow hands out readonly copies; selectShow only stores it.
    flow.selectShow(mine as MyShowInfo);
  }
  if (!flow.show.value) await flow.fetchMyShow();
  return flow.show.value ? null : '/stream';
}

/** The episode is on air (being recorded or streamed), so its end time does not end it. */
async function isOnAir(showId: number): Promise<boolean> {
  const { showsApi } = await import('./api');
  try {
    return (await showsApi.get(showId)).on_air === true;
  } catch {
    return false;
  }
}

/**
 * The Studio (/stream/live) is open for soundchecks at any time and closes at
 * the end time, unless the episode is still on air: then a host who reloaded
 * or lost the connection can go live again. A closed Studio, and a
 * pre-recorded episode, send the user to the episode. Live in this tab: On Air.
 */
export async function studioGate(
  to: { query: LocationQuery },
  _from: unknown,
  next: FlowGuardNext
): Promise<void> {
  const redirect = await selectFlowShow(to.query);
  if (redirect) {
    next(redirect);
    return;
  }
  const { useHostFlow, liveStreamShowId } = await import('./composables');
  const flow = useHostFlow();
  const show = flow.show.value!;
  const episode = `/shows/${show.id}`;
  if (liveStreamShowId() === show.id) {
    next({ path: '/stream/on-air', query: { show: String(show.id) } });
    return;
  }
  if (show.prerecorded_confirmed_at) {
    next(episode);
    return;
  }
  if (isShowEnded(show) && !(await isOnAir(show.id))) {
    next(episode);
    return;
  }
  flow.selectMode('live');
  next();
}

/**
 * On Air (/stream/on-air). A live episode shows it only while this tab is live
 * (or reconnecting); otherwise the Studio. Pre-recorded episodes keep today's
 * waiting room.
 */
export async function onAirGate(
  to: { query: LocationQuery },
  _from: unknown,
  next: FlowGuardNext
): Promise<void> {
  const redirect = await selectFlowShow(to.query);
  if (redirect) {
    next(redirect);
    return;
  }
  const { useHostFlow, liveStreamShowId } = await import('./composables');
  const flow = useHostFlow();
  const show = flow.show.value!;
  if (flow.uploadMode.value === 'prerecorded' || liveStreamShowId() === show.id) {
    next();
    return;
  }
  next({ path: '/stream/live', query: { show: String(show.id) } });
}

/** Old waiting room and streaming URLs: On Air while live, else the Studio. */
async function legacyStreamRedirect(
  to: { query: LocationQuery },
  _from: unknown,
  next: FlowGuardNext
): Promise<void> {
  const { useHostFlow, liveStreamShowId } = await import('./composables');
  const flow = useHostFlow();
  const onAir = flow.uploadMode.value === 'prerecorded' || liveStreamShowId() !== null;
  next({ path: onAir ? '/stream/on-air' : '/stream/live', query: to.query });
}

const router = createRouter({
  history: createWebHashHistory(),
  routes: [
    {
      path: '/login',
      name: 'login',
      component: LoginPage,
      meta: { requiresAuth: false },
    },
    {
      path: '/',
      // Redirect handled by beforeEach guard (role-aware)
      redirect: '/dashboard',
    },
    ...['forgot-password', 'reset-password', 'verify-email'].map((name) => ({
      path: `/${name}`,
      name,
      component: () => import('./pages/RecoveryPage.vue'),
      meta: { requiresAuth: false, recovery: true },
    })),
    {
      // Flow rev 104: the email moved to Edit profile.
      path: '/recovery-email',
      redirect: '/profile',
    },
    {
      // Flow screens welcome-you / welcome-about / welcome-links: the one-time
      // form after the first password. No nav bar (`bare`).
      path: '/welcome',
      name: 'welcome',
      component: () => import('./pages/WelcomePage.vue'),
      meta: { requiresAuth: true, bare: true },
    },
    {
      path: '/dashboard',
      name: 'dashboard',
      component: HostDashboardPage,
      // Landing page for everyone except guests.
      meta: { requiresAuth: true, roles: ['admin', 'superadmin', 'host'] },
    },
    {
      // The station's week (flow rev 124): premieres, reruns and playlist times.
      // Called Timetable since flow rev 130; the route name stays for the tour keys.
      path: '/timetable',
      name: 'schedule',
      component: () => import('./pages/SchedulePage.vue'),
      meta: { requiresAuth: true, roles: ['admin', 'superadmin', 'host'] },
    },
    {
      path: '/shows',
      name: 'shows',
      // Shows: the user's series as cards (My Shows), then every other Show.
      component: HostMyShowsPage,
      // Everyone except guests.
      meta: { requiresAuth: true, roles: ['admin', 'superadmin', 'host'] },
    },
    {
      // Hosts and admins get the New Show screen; guests keep the ShowWizard.
      path: '/shows/new',
      name: 'show-create',
      component: ShowCreatePage,
      meta: { requiresAuth: true },
    },
    {
      // Book Slot, or Upload Your Set with ?mode=prerecorded.
      path: '/shows/:slug/book',
      name: 'show-book',
      component: BookSlotPage,
      meta: { requiresAuth: true, roles: ['admin', 'superadmin', 'host'] },
    },
    {
      // A Show (series) by its slug, with its episodes. Every host may view
      // it; only its owner or a co-host books (API `can_edit`).
      path: '/shows/:slug',
      name: 'show-series',
      component: ShowSeriesPage,
      meta: { requiresAuth: true, roles: ['admin', 'superadmin', 'host'] },
    },
    {
      // One episode (dated show). Numbers only, so a slug never lands here.
      path: '/shows/:id(\\d+)',
      name: 'show-detail',
      // Hosts and admins get the flow's episode screens; guests the old page.
      component: hostPage(HostEpisodePage, ShowDetailPage),
      // Hosts may view any show and edit the ones they host; guests reach the
      // detail of the show they're assigned to. Finer-grained edit gating lives
      // in ShowDetailPage + the backend (which restricts guests to their show).
      meta: { requiresAuth: true, roles: ['admin', 'superadmin', 'host', 'guest'] },
    },
    {
      // Flow screen `announce`: the composer of an episode's pre- or post-announcement.
      path: '/shows/:id(\\d+)/announce/:slot(pre|post)',
      name: 'show-announce',
      component: HostAnnouncePage,
      meta: { requiresAuth: true, roles: ['admin', 'superadmin', 'host'] },
    },
    {
      // Flow screens edit-recording*: the Edit recording page, from the Recording card (#883).
      path: '/shows/:id(\\d+)/edit-recording',
      name: 'show-edit-recording',
      component: HostEditRecordingPage,
      meta: { requiresAuth: true, roles: ['admin', 'superadmin', 'host'] },
    },
    {
      // The music when no show is live. The nav shows it only where the server has playlists.
      path: '/playlists',
      name: 'playlists',
      component: () => import('./pages/PlaylistsPage.vue'),
      meta: { requiresAuth: true, roles: ['admin', 'superadmin', 'host'] },
    },
    {
      // Old links: Schedule before rev 130, Week plan before rev 124.
      path: '/schedule',
      redirect: '/timetable',
    },
    {
      path: '/playlists/week',
      redirect: '/timetable',
    },
    {
      // Jingles before rev 132: now on each playlist and on Playlist settings.
      path: '/playlists/jingles',
      redirect: '/playlists',
    },
    {
      path: '/playlists/:id(\\d+)',
      name: 'playlist',
      component: () => import('./pages/PlaylistPage.vue'),
      meta: { requiresAuth: true, roles: ['admin', 'superadmin', 'host'] },
    },
    {
      // The second tab of a playlist.
      path: '/playlists/:id(\\d+)/when',
      name: 'playlist-when',
      component: () => import('./pages/PlaylistPage.vue'),
      meta: { requiresAuth: true, roles: ['admin', 'superadmin', 'host'] },
    },
    {
      // The third tab of a playlist.
      path: '/playlists/:id(\\d+)/jingles',
      name: 'playlist-jingles',
      component: () => import('./pages/PlaylistPage.vue'),
      meta: { requiresAuth: true, roles: ['admin', 'superadmin', 'host'] },
    },
    {
      path: '/stream',
      component: FlowLayout,
      meta: { requiresAuth: true },
      children: [
        {
          path: '',
          name: 'stream',
          // Smart redirect: fetch show state, then route to correct child
          beforeEnter: async (_to, _from, next) => {
            const { useHostFlow } = await import('./composables');
            const flow = useHostFlow();
            await flow.fetchMyShow();
            // A host's live episode opens the Studio (its gate sends them to
            // the episode while it is closed).
            const show = flow.show.value;
            if (
              show &&
              useAuthStore().user?.role === 'host' &&
              !show.prerecorded_confirmed_at &&
              (flow.currentStep.value === 'mode' || flow.currentStep.value === 'live')
            ) {
              next({ path: '/stream/live', query: { show: String(show.id) } });
              return;
            }
            // The media type is chosen on the show dashboard now, so an
            // unconfigured ("mode") show redirects to its detail page.
            if (flow.currentStep.value === 'mode' && show) {
              next(`/shows/${show.id}`);
              return;
            }
            const stepRouteMap: Record<string, string> = {
              'not-assigned': '/stream/not-assigned',
              select: '/shows',
              upload: '/stream/upload',
              confirm: '/stream/confirm',
              live: '/stream/live',
              'on-air': '/stream/on-air',
            };
            const target = stepRouteMap[flow.currentStep.value] ?? '/shows';
            next(target);
          },
          // Placeholder component (never actually renders due to redirect)
          component: FlowNotAssigned,
        },
        {
          // Show selection now lives on the merged /shows page.
          path: 'select',
          redirect: '/shows',
        },
        {
          // Legacy redirects: the info and mode steps have been removed.
          path: 'info',
          redirect: '/shows',
        },
        {
          path: 'mode',
          redirect: '/shows',
        },
        {
          path: 'upload',
          name: 'stream-upload',
          component: FlowUpload,
          beforeEnter: sendHostToEpisode,
        },
        {
          path: 'confirm',
          name: 'stream-confirm',
          component: FlowConfirm,
          beforeEnter: sendHostToEpisode,
        },
        {
          // The Studio.
          path: 'live',
          name: 'stream-live',
          component: FlowLive,
          beforeEnter: studioGate,
        },
        {
          path: 'on-air',
          name: 'stream-on-air',
          component: FlowOnAirPage,
          beforeEnter: onAirGate,
        },
        ...['waiting', 'streaming'].map((path) => ({
          // Legacy URLs (never render: the guard redirects).
          path,
          component: FlowNotAssigned,
          beforeEnter: legacyStreamRedirect,
        })),
        {
          path: 'not-assigned',
          name: 'stream-not-assigned',
          component: FlowNotAssigned,
        },
      ],
    },
    {
      path: '/users',
      name: 'users',
      component: UsersPage,
      meta: { requiresAuth: true, roles: ['admin', 'superadmin'] },
    },
    {
      path: '/users/:id',
      name: 'user-edit',
      component: UserEditPage,
      meta: { requiresAuth: true, roles: ['admin', 'superadmin'] },
    },
    {
      path: '/calendar',
      name: 'calendar',
      component: CalendarPage,
      // Admins only: hosts see their dates on their Show pages (the role guard sends them to Dashboard).
      meta: { requiresAuth: true, roles: ['admin', 'superadmin'] },
    },
    {
      path: '/config',
      name: 'config',
      component: ConfigPage,
      meta: { requiresAuth: true, roles: ['admin', 'superadmin'] },
    },
    {
      // Configuration › Help tours: the texts of the page help tours, on or off per tour and step.
      path: '/admin/tours',
      name: 'admin-tours',
      component: () => import('./pages/TourTextsPage.vue'),
      meta: { requiresAuth: true, roles: ['admin', 'superadmin'] },
    },
    {
      // Configuration › Playlist settings: the standard playlist and station-wide playlist settings.
      path: '/playlist-settings',
      name: 'admin-playlist-settings',
      component: () => import('./pages/PlaylistSettingsPage.vue'),
      meta: { requiresAuth: true, roles: ['admin', 'superadmin'] },
    },
    {
      // Configuration › Track library: every playlist audio file, stored once.
      path: '/track-library',
      name: 'admin-track-library',
      component: () => import('./pages/TrackLibraryPage.vue'),
      meta: { requiresAuth: true, roles: ['admin', 'superadmin'] },
    },
    {
      path: '/admin/instagram',
      name: 'admin-instagram',
      component: () => import('./pages/AdminInstagramPage.vue'),
      meta: { requiresAuth: true, roles: ['admin', 'superadmin'] },
    },
    {
      // Flow screens profile / profile-edit (#1117): the own profile.
      path: '/profile',
      name: 'profile',
      component: () => import('./pages/ProfilePage.vue'),
      meta: { requiresAuth: true, roles: ['admin', 'superadmin', 'host'] },
    },
    {
      // Flow screen profile-view: another host's profile, read-only.
      path: '/profile/:username',
      name: 'profile-view',
      component: () => import('./pages/ProfilePage.vue'),
      meta: { requiresAuth: true, roles: ['admin', 'superadmin', 'host'] },
    },
    {
      path: '/change-password',
      name: 'change-password',
      component: ChangePasswordPage,
      meta: { requiresAuth: true },
    },
  ],
});

/**
 * Where an authenticated user should land. Guests go to the detail page of the
 * show they're assigned to (falling back to the not-assigned screen); everyone
 * else gets the dashboard.
 */
async function landingRoute(role: string | undefined): Promise<string> {
  if (role === 'guest') {
    const { useHostFlow } = await import('./composables');
    const flow = useHostFlow();
    await flow.fetchMyShow();
    const first = flow.shows.value[0];
    return first ? `/shows/${first.id}` : '/stream/not-assigned';
  }
  return '/dashboard';
}

/**
 * The page to open after login, from `?redirect=`. Only an app page that needs
 * a login: never the login page, a recovery page or another site.
 */
export function returnPath(appRouter: Router, value: unknown): string | null {
  if (typeof value !== 'string' || !value.startsWith('/')) return null;
  const target = appRouter.resolve(value);
  return target.matched.length > 0 && target.meta.requiresAuth !== false ? target.fullPath : null;
}

/**
 * An API call answered 401: the session has expired. Forget the user and open
 * the login page, which leads back to this page. Without a user there is
 * nothing to end: the auth check at page load (the guard handles it) or a later
 * 401 of parallel calls (the first one already navigates).
 */
export function expireSession(): void {
  const authStore = useAuthStore();
  if (!authStore.user) return;
  authStore.user = null;
  const redirect = returnPath(router, router.currentRoute.value.fullPath);
  void router.push({ name: 'login', query: redirect ? { redirect } : {} });
}

setUnauthorizedHandler(expireSession);

// Navigation guard for auth
router.beforeEach(async (to, _from, next) => {
  const authStore = useAuthStore();

  // Try to restore session on first load
  if (!authStore.initialized) {
    await authStore.checkAuth();
  }

  const requiresAuth = to.meta.requiresAuth !== false;
  const requiredRoles = to.meta.roles as string[] | undefined;

  if (requiresAuth && !authStore.isAuthenticated) {
    next({ name: 'login', query: { redirect: to.fullPath } });
    return;
  }

  // Force a self-chosen password before anything else is reachable.
  if (
    authStore.isAuthenticated &&
    authStore.user?.must_change_password &&
    to.name !== 'change-password' &&
    !to.meta.recovery
  ) {
    next({ name: 'change-password' });
    return;
  }

  // Then the one-time welcome form, until it is finished or skipped.
  const welcome =
    authStore.isAuthenticated &&
    !authStore.user?.must_change_password &&
    authStore.user?.welcome_pending === true;
  if (welcome && to.name !== 'welcome' && !to.meta.recovery) {
    next({ name: 'welcome' });
    return;
  }
  if (!welcome && to.name === 'welcome') {
    next(await landingRoute(authStore.user?.role));
    return;
  }

  if (requiredRoles && authStore.user && !requiredRoles.includes(authStore.user.role)) {
    // Insufficient role → send the user to their natural landing page.
    next(await landingRoute(authStore.user.role));
    return;
  }

  if (to.name === 'login' && authStore.isAuthenticated) {
    next(await landingRoute(authStore.user?.role));
    return;
  }

  // Redirect '/' based on role
  if (to.path === '/' && authStore.isAuthenticated) {
    next(await landingRoute(authStore.user?.role));
    return;
  }

  next();
});

export default router;

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createApp, h, nextTick, type App } from 'vue';
import { createPinia } from 'pinia';
import { createMemoryHistory, createRouter, RouterView, type Router } from 'vue-router';
import { useAuthStore } from '../stores/auth';
import WelcomePage from '../pages/WelcomePage.vue';
import type { Profile, ProfileInput, ProfilePlatform } from '../api';
import type { RecoveryStatus } from '../api/recovery';
import { expectFlow } from '../flow/expectFlow';
import { resetCropper, stubImages } from './cropFakes';

vi.mock('cropperjs', () => import('./cropFakes'));

const platform = (
  key: string,
  name: string,
  group: ProfilePlatform['group'],
  prefix: string,
  suffix = ''
): ProfilePlatform => ({ key, name, group, prefix, suffix, at: false, hint: 'yourhandle' });

const PLATFORMS: ProfilePlatform[] = [
  platform('instagram', 'Instagram', 'common', 'instagram.com/'),
  platform('soundcloud', 'SoundCloud', 'common', 'soundcloud.com/'),
  platform('mixcloud', 'Mixcloud', 'common', 'mixcloud.com/'),
  platform('bandcamp', 'Bandcamp', 'common', '', '.bandcamp.com'),
  platform('youtube', 'YouTube', 'social', 'youtube.com/@'),
];

/** A new host: nothing filled in yet. */
const EMPTY: Profile = {
  username: 'lena',
  display_name: null,
  name: 'lena',
  role: 'host',
  about: null,
  aka: null,
  tagline: null,
  tags: [],
  crew: null,
  city: null,
  since: '2026-12-16 10:00:00',
  online: true,
  photo_url: null,
  photo_srcset: null,
  shows: [],
  links: [],
};

let app: App | undefined;
let root: HTMLDivElement;
let requests: string[];
let saved: ProfileInput[];
let emails: string[];
let recovery: RecoveryStatus;
/** What GET /api/profile answers. */
let own: Profile;

beforeEach(() => {
  requests = [];
  own = EMPTY;
  saved = [];
  emails = [];
  recovery = { enabled: true, eligible: true, email: null };
  root = document.createElement('div');
  document.body.appendChild(root);
  URL.createObjectURL = () => 'blob:photo';
  URL.revokeObjectURL = () => {};
  stubImages();
  resetCropper();
  vi.stubGlobal(
    'fetch',
    vi.fn(async (url: string, options?: RequestInit) => {
      const method = options?.method ?? 'GET';
      requests.push(`${method} ${url}`);
      const body = () => JSON.parse(options!.body as string);
      switch (`${method} ${url}`) {
        case 'GET /api/profile':
          return Response.json({ profile: own, platforms: PLATFORMS });
        case 'GET /api/auth/recovery':
          return Response.json(recovery);
        case 'PUT /api/profile':
          saved.push(body());
          return Response.json(EMPTY);
        case 'POST /api/profile/photo':
          return Response.json({ ...EMPTY, photo_srcset: '/api/img?k=users/1/photo 160w' });
        case 'POST /api/auth/welcome/email':
          emails.push(body().email);
          return Response.json({ success: true });
        case 'POST /api/auth/welcome/done':
          return Response.json({ success: true });
        default:
          throw new Error(`Unexpected API request: ${method} ${url}`);
      }
    })
  );
});

afterEach(() => {
  app?.unmount();
  app = undefined;
  root.remove();
  vi.unstubAllGlobals();
});

async function mount(): Promise<Router> {
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [
      { path: '/welcome', component: WelcomePage },
      { path: '/dashboard', component: { render: () => h('div', 'Dashboard screen') } },
    ],
  });
  const pinia = createPinia();
  app = createApp({ render: () => h(RouterView) });
  app.use(pinia).use(router);
  useAuthStore(pinia).user = { id: 1, username: 'lena', role: 'host', welcome_pending: true };
  await router.push('/welcome');
  await router.isReady();
  app.mount(root);
  await settle();
  return router;
}

async function settle() {
  for (let i = 0; i < 5; i++) {
    await new Promise((resolve) => setTimeout(resolve, 0));
    await nextTick();
  }
}

/** A button of the step on screen: the other steps stay in the page, hidden. */
function button(text: string): HTMLButtonElement {
  const found = [...root.querySelectorAll('button')].find(
    (b) => !b.closest('[style*="display: none"]') && b.textContent?.trim() === text
  );
  if (!found) throw new Error(`No button "${text}"`);
  return found;
}

async function click(text: string) {
  button(text).click();
  await settle();
}

function type(el: Element | null, value: string) {
  const input = el as HTMLInputElement | HTMLTextAreaElement;
  input.value = value;
  input.dispatchEvent(new Event('input'));
}

const input = (selector: string) => root.querySelector(selector);

async function toStep(n: 2 | 3) {
  type(input('input[type="email"]'), 'lena@example.org');
  await click('Continue');
  if (n === 3) await click('Continue');
}

describe('Welcome form', () => {
  it('Welcome · You matches the flow', async () => {
    await mount();
    await expectFlow('welcome-you', root);
  });

  it('Welcome · About matches the flow', async () => {
    await mount();
    await toStep(2);
    await expectFlow('welcome-about', root);
  });

  it('Welcome · Links matches the flow', async () => {
    await mount();
    await toStep(3);
    await expectFlow('welcome-links', root);
  });

  it('Continue waits for an email; a click on it marks the field', async () => {
    await mount();
    expect(button('Continue').getAttribute('aria-disabled')).toBe('true');
    await click('Continue');
    expect(root.querySelector('[role="alert"]')?.textContent).toBe('Add your email to continue.');
    expect(requests.filter((r) => !r.startsWith('GET'))).toEqual([]);

    type(input('input[type="email"]'), 'not-an-email');
    expect(button('Continue').getAttribute('aria-disabled')).toBe('true');
    type(input('input[type="email"]'), ' Lena@Example.org ');
    type(input('input[autocomplete="name"]'), 'Lena K.');
    await click('Continue');
    expect(emails).toEqual(['lena@example.org']);
    expect(saved[0]).toMatchObject({ display_name: 'Lena K.', about: '' });
    expect(button('Skip the rest')).toBeTruthy();
  });

  it('shows an email that is already confirmed, and sends no link for it', async () => {
    recovery.email = 'lena@example.org';
    await mount();
    expect((input('input[type="email"]') as HTMLInputElement).value).toBe('lena@example.org');
    await click('Continue');
    expect(emails).toEqual([]);
    expect(button('Skip the rest')).toBeTruthy();
  });

  it('marks only the email as required, with a legend in the card head', async () => {
    await mount();
    const head = root.querySelector('.board-card-head');
    expect(head?.querySelector('.legend')?.textContent).toBe('* Required');
    const email = input('input[type="email"]');
    expect(email?.getAttribute('aria-required')).toBe('true');
    expect(email?.closest('label')?.querySelector('.mark')?.textContent).toBe('*');
    const marked = [...root.querySelectorAll('label .mark')];
    expect(marked).toHaveLength(1);
  });

  it('shows every saved profile field and saves what is typed', async () => {
    own = { ...EMPTY, aka: 'DJ Lena', tags: ['Soul', 'Disco'], city: 'Berlin' };
    recovery.email = 'lena@example.org';
    await mount();
    const value = (selector: string) => (input(selector) as HTMLInputElement).value;
    expect(value('input[placeholder="Other names you play as"]')).toBe('DJ Lena');
    await click('Continue');
    expect(value('#welcome-tags')).toBe('Soul, Disco');
    expect(value('input[autocomplete="address-level2"]')).toBe('Berlin');

    type(input('input[placeholder="One line about your sound"]'), 'Soul, disco and slow house.');
    type(input('#welcome-tags'), 'Soul, Disco, , House ');
    type(input('input[placeholder="Label or collective"]'), 'Sunday Club');
    await click('Continue');
    expect(saved.at(-1)).toMatchObject({
      aka: 'DJ Lena',
      tagline: 'Soul, disco and slow house.',
      tags: ['Soul', 'Disco', 'House'],
      crew: 'Sunday Club',
      city: 'Berlin',
    });
  });

  it('without email sending there is no Email field and nothing is required', async () => {
    recovery.enabled = false;
    await mount();
    expect(input('input[type="email"]')).toBeNull();
    expect(root.querySelector('.legend')).toBeNull();
    expect(button('Continue').getAttribute('aria-disabled')).toBe('false');
    await click('Continue');
    expect(requests).not.toContain('POST /api/auth/welcome/email');
    expect(saved).toHaveLength(1);
  });

  it('Back keeps what is typed and sends no second link', async () => {
    await mount();
    await toStep(2);
    type(input('textarea'), 'Soul and disco.');
    await click('Back');
    await click('Continue');
    expect(emails).toEqual(['lena@example.org']);
    expect((input('textarea') as HTMLTextAreaElement).value).toBe('Soul and disco.');
  });

  it('Skip the rest saves what is typed and ends the form for good', async () => {
    const router = await mount();
    await toStep(2);
    type(input('textarea'), 'Soul and disco.');
    await click('Skip the rest');
    expect(saved.at(-1)).toMatchObject({ about: 'Soul and disco.' });
    expect(requests.at(-1)).toBe('POST /api/auth/welcome/done');
    expect(useAuthStore().user?.welcome_pending).toBe(false);
    expect(router.currentRoute.value.path).toBe('/dashboard');
  });

  it('Save and finish saves the links and opens the Dashboard', async () => {
    const router = await mount();
    await toStep(3);
    type(input('#profile-instagram'), 'lena.brunch');
    await click('Save and finish');
    expect(saved.at(-1)?.links).toEqual([
      { platform: 'instagram', value: 'lena.brunch' },
      { platform: 'soundcloud', value: '' },
      { platform: 'mixcloud', value: '' },
      { platform: 'bandcamp', value: '' },
    ]);
    expect(requests.at(-1)).toBe('POST /api/auth/welcome/done');
    expect(router.currentRoute.value.path).toBe('/dashboard');
  });

  it('a server error keeps the user on the step', async () => {
    await mount();
    vi.mocked(fetch).mockResolvedValueOnce(
      Response.json({ error: 'This email address is already in use.' }, { status: 409 })
    );
    type(input('input[type="email"]'), 'taken@example.org');
    await click('Continue');
    expect(root.querySelector('[role="alert"]')?.textContent).toBe(
      'This email address is already in use.'
    );
    expect(saved).toEqual([]);
    expect(button('Upload photo')).toBeTruthy();
  });
});

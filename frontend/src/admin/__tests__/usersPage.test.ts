import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { createPinia, setActivePinia } from 'pinia';
import { createApp, nextTick, type App } from 'vue';
import UsersPage from '../pages/UsersPage.vue';
import { useAuthStore } from '../stores/auth';

let app: App;
let root: HTMLDivElement;
let calls: string[];
let created: unknown;

async function settle() {
  for (let i = 0; i < 6; i++) {
    await Promise.resolve();
    await nextTick();
    await new Promise((r) => setTimeout(r));
  }
}

beforeEach(async () => {
  calls = [];
  created = undefined;
  const base = { role: 'host', created_at: '2026-11-14 14:08:48' };
  vi.stubGlobal(
    'fetch',
    vi.fn(async (url: string, options?: RequestInit) => {
      const method = options?.method ?? 'GET';
      calls.push(`${method} ${url}`);
      if (method === 'POST') {
        created = JSON.parse(options!.body as string);
        return Response.json({ user: { ...base, id: 9, username: 'mira' }, password: 'pw' });
      }
      return Response.json({
        users: [
          { ...base, id: 2, username: 'fynn', last_online_at: '2026-12-07 18:51:04' },
          { ...base, id: 3, username: 'paul', last_online_at: null },
        ],
      });
    })
  );
  const pinia = createPinia();
  setActivePinia(pinia);
  useAuthStore().user = { id: 1, username: 'boss', role: 'admin' } as never;
  root = document.createElement('div');
  document.body.appendChild(root);
  app = createApp(UsersPage);
  app.use(pinia);
  app.component('RouterLink', { template: '<a><slot /></a>' });
  app.mount(root);
  await settle();
});

afterEach(() => {
  app.unmount();
  document.body.innerHTML = '';
  vi.unstubAllGlobals();
});

it('shows when each user was last online, read as UTC', () => {
  const rows = [...root.querySelectorAll('tbody tr')].map((r) => r.children[2].textContent);
  const at = new Date('2026-12-07T18:51:04Z');
  expect(rows).toEqual([
    at.toLocaleString([], { dateStyle: 'medium', timeStyle: 'short' }),
    'Never',
  ]);
});

it('creates a host from a username and a role only', async () => {
  root.querySelector<HTMLButtonElement>('.page-header button')!.click();
  await settle();
  const form = document.querySelector<HTMLFormElement>('.create-form')!;
  expect(form.querySelectorAll('input, select')).toHaveLength(2);
  const name = form.querySelector('input')!;
  name.value = 'mira';
  name.dispatchEvent(new Event('input'));
  form.dispatchEvent(new Event('submit', { cancelable: true }));
  await settle();
  expect(created).toEqual({ username: 'mira', role: 'host' });
  expect(calls.filter((c) => c.includes('/api/artists'))).toEqual([]);
});

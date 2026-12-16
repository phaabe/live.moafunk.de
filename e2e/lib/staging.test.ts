// Unit tests of the booking and clean-up helpers: no browser and no staging box (ssh is a stub).
// Run: npm run unit
import assert from 'node:assert/strict';
import { chmodSync, mkdtempSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { beforeEach, test } from 'node:test';
import type { Page } from '@playwright/test';
import { bookSlot, deleteLeftovers, deleteShow } from './staging.ts';

// Stub ssh: logs the request (its last argument) and answers like the box.
const bin = mkdtempSync(join(tmpdir(), 'e2e-ssh-'));
const requests = join(bin, 'requests');
writeFileSync(
  join(bin, 'ssh'),
  `#!/bin/sh\nfor last; do :; done\necho "$last" >>"${requests}"\necho 'deleted 0 test Show(s)'\n`
);
chmodSync(join(bin, 'ssh'), 0o755);
process.env.PATH = `${bin}:${process.env.PATH}`;
const boxRequests = () => readFileSync(requests, 'utf8').split('\n').filter(Boolean);

function response(status: number, body: unknown = {}) {
  return {
    ok: () => status >= 200 && status < 300,
    status: () => status,
    text: async () => JSON.stringify(body),
    json: async () => body,
  };
}

/** A page whose API answers from `routes` ("METHOD url"), 404 otherwise; it logs each call. */
function fakePage(routes: Record<string, ReturnType<typeof response>>) {
  const calls: string[] = [];
  const call = (method: string) => async (url: string) => {
    calls.push(`${method} ${url}`);
    return routes[`${method} ${url}`] ?? response(404);
  };
  const post = async (url: string, options: { data: unknown }) => {
    calls.push(`POST ${url} ${JSON.stringify(options.data)}`);
    return routes[`POST ${url}`] ?? response(404);
  };
  const goto = async (url: string) => calls.push(`goto ${url}`);
  const page = {
    request: { get: call('GET'), delete: call('DELETE'), post },
    goto,
  } as unknown as Page;
  return { page, calls };
}

beforeEach(() => writeFileSync(requests, ''));

test('bookSlot books a slot that passes midnight with its real end', async () => {
  const { page, calls } = fakePage({
    'POST /api/series/e2e-1-live/episodes': response(200, { id: 5 }),
  });
  // 23:58 in Berlin (UTC+1 in December), one hour long.
  const start = new Date('2026-12-15T22:58:00Z');
  const id = await bookSlot(page, 'e2e-1-live', start, new Date(start.getTime() + 60 * 60_000));
  assert.equal(id, 5);
  assert.deepEqual(boxRequests(), ['e2e-free-slot 2026-12-15 23:58 00:58']);
  assert.deepEqual(calls, [
    'POST /api/series/e2e-1-live/episodes {"date":"2026-12-15","start_time":"23:58","end_time":"00:58","mode":"live"}',
    'goto /#/shows/5',
  ]);
});

test('deleteShow deletes the episodes, then runs e2e-cleanup on the box', async () => {
  const { page, calls } = fakePage({
    'DELETE /api/shows/7': response(200),
    'DELETE /api/shows/8': response(200),
  });
  await deleteShow(page, [7, 8]);
  assert.deepEqual(calls, ['DELETE /api/shows/7', 'DELETE /api/shows/8']);
  assert.deepEqual(boxRequests(), ['e2e-cleanup']);
});

test('deleteShow fails on a refused episode delete and leaves the Show for the next run', async () => {
  const { page } = fakePage({ 'DELETE /api/shows/7': response(403, { error: 'Forbidden' }) });
  await assert.rejects(deleteShow(page, [7]), /DELETE \/api\/shows\/7: 403/);
  assert.deepEqual(boxRequests(), []);
});

test('deleteLeftovers deletes the episodes of e2e Shows only, then cleans up once', async () => {
  const { page, calls } = fakePage({
    'GET /api/series': response(200, {
      series: [
        { slug: 'e2e-1-live', name: 'e2e-1-live' },
        { slug: 'jazz', name: 'Jazz' },
        { slug: 'e2e-1-set', name: 'e2e-1-set' },
      ],
    }),
    'GET /api/series/e2e-1-live': response(200, { episodes: [{ id: 3 }] }),
    'GET /api/series/e2e-1-set': response(200, { episodes: [] }),
    'DELETE /api/shows/3': response(200),
  });
  await deleteLeftovers(page);
  assert.deepEqual(calls, [
    'GET /api/series',
    'GET /api/series/e2e-1-live',
    'GET /api/series/e2e-1-set',
    'DELETE /api/shows/3',
  ]);
  assert.deepEqual(boxRequests(), ['e2e-cleanup']);
});

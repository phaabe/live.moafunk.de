import { describe, expect, it } from 'vitest';
import type { ShowDetail } from '../api';
import { episodeLinks, subscribeLinks } from '../calendar';

const show = (over: Partial<ShowDetail> = {}) =>
  ({
    id: 42,
    title: 'Brunchtime #31',
    date: '2026-10-25',
    start_time: '12:00',
    end_time: '14:00',
    stream_mode: 'live',
    host_username: 'lena',
    hosts: [
      { user_id: 1, username: 'lena', role: 'owner' },
      { user_id: 2, username: 'jonas', role: 'episode' },
    ],
    ...over,
  }) as ShowDetail;

describe('episodeLinks', () => {
  it('puts the episode in UTC into the Google and Outlook links', () => {
    // 25.10.2026 is the day Berlin goes back to winter time: 12:00 is 11:00 UTC.
    const links = episodeLinks(show(), 'https://admin.example/')!;
    const google = new URL(links.google).searchParams;
    expect(google.get('action')).toBe('TEMPLATE');
    expect(google.get('text')).toBe('Brunchtime #31 · Moafunk');
    expect(google.get('dates')).toBe('20261025T110000Z/20261025T130000Z');
    expect(google.get('details')).toBe(
      'Live\nHosts: lena, jonas\nhttps://admin.example/#/shows/42'
    );
    const outlook = new URL(links.outlook).searchParams;
    expect(outlook.get('rru')).toBe('addevent');
    expect(outlook.get('subject')).toBe('Brunchtime #31 · Moafunk');
    expect(outlook.get('startdt')).toBe('2026-10-25T11:00:00.000Z');
    expect(outlook.get('enddt')).toBe('2026-10-25T13:00:00.000Z');
    expect(links.ics).toBe('/api/shows/42/calendar.ics');
  });

  it('ends an overnight episode on the next day', () => {
    const links = episodeLinks(show({ start_time: '23:00', end_time: '01:00' }))!;
    expect(new URL(links.google).searchParams.get('dates')).toBe(
      '20261025T220000Z/20261026T000000Z'
    );
  });

  it('gives no links while the episode has no time', () => {
    expect(episodeLinks(show({ start_time: '' }))).toBeNull();
  });
});

describe('subscribeLinks', () => {
  it('uses webcal for Google and Apple, the https link for Outlook', () => {
    const feed = 'https://admin.example/api/calendar/feed/tok.ics';
    const links = subscribeLinks(feed);
    expect(links.apple).toBe('webcal://admin.example/api/calendar/feed/tok.ics');
    expect(new URL(links.google).searchParams.get('cid')).toBe(links.apple);
    const outlook = new URL(links.outlook).searchParams;
    expect(outlook.get('url')).toBe(feed);
    expect(outlook.get('name')).toBe('Moafunk · your episodes');
  });
});

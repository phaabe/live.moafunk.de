import { describe, expect, it } from 'vitest';
import { searchHosts } from '../hostSearch';

const hosts = ['banana', 'nadia', 'jonas', 'nicola', 'anna', 'mira'].map((username) => ({
  username,
}));
const names = (text: string) => searchHosts(hosts, text).map((h) => h.username);

describe('searchHosts', () => {
  it('lists start matches, then inside matches, then letters in order', () => {
    expect(names('na')).toEqual(['nadia', 'banana', 'jonas', 'anna', 'nicola']);
  });

  it('ignores case and spaces around the text', () => {
    expect(names('  MIR ')).toEqual(['mira']);
  });

  it('needs the letters in this order', () => {
    expect(names('jns')).toEqual(['jonas']);
    expect(names('snj')).toEqual([]);
  });

  it('gives all hosts for no text', () => {
    expect(names('')).toEqual(['banana', 'nadia', 'jonas', 'nicola', 'anna', 'mira']);
  });
});

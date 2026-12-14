/**
 * The items whose name matches the typed text, best first: names that start
 * with it, then names that contain it, then names with its letters in this
 * order ("jns" finds jonas). Ties keep the list's order. No text: all.
 */
export function fuzzySearch<T>(items: T[], text: string, name: (item: T) => string): T[] {
  const query = [...text.trim().toLowerCase()];
  if (!query.length) return items;
  return items
    .map((item) => ({ item, rank: rank(name(item).toLowerCase(), query) }))
    .filter((m) => m.rank >= 0)
    .sort((a, b) => a.rank - b.rank)
    .map((m) => m.item);
}

/** The host accounts that match the typed text, by username (see fuzzySearch). */
export const searchHosts = <T extends { username: string }>(accounts: T[], text: string): T[] =>
  fuzzySearch(accounts, text, (a) => a.username);

/** 0 starts with the query, 1 contains it, 2 has its letters in order, -1 no match. */
function rank(name: string, query: string[]): number {
  const text = query.join('');
  if (name.startsWith(text)) return 0;
  if (name.includes(text)) return 1;
  let found = 0;
  for (const letter of name) if (letter === query[found]) found++;
  return found === query.length ? 2 : -1;
}

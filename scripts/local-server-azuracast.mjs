// Fake AzuraCast for scripts/local-server.sh. It answers now playing and the
// queue, so the backend reports the playlists as up and the pages let you
// change playlist times. Every other call gets a quiet empty answer; nothing
// plays and no file is kept.
import { createServer } from 'node:http';

const port = Number(process.env.PORT);
let id = 100;

createServer((req, res) => {
  const path = new URL(req.url ?? '/', 'http://localhost').pathname;
  let body;
  if (path.startsWith('/api/nowplaying/')) {
    body = { is_online: true, now_playing: null, playing_next: null };
  } else if (req.method === 'GET' && /\/(playlists|queue|order)$/.test(path)) {
    body = [];
  } else if (path.endsWith('/profile/edit')) {
    body = { backend_config: {} };
  } else if (path.endsWith('/status')) {
    body = { backendRunning: true, frontendRunning: true };
  } else if (req.method === 'GET') {
    // Files and history: pages of rows.
    body = { rows: [], total_pages: 1 };
  } else if (req.method === 'POST') {
    body = { success: true, id: ++id };
  } else {
    body = { success: true };
  }
  req.resume();
  res.writeHead(200, { 'content-type': 'application/json' });
  res.end(JSON.stringify(body));
}).listen(port, '127.0.0.1');

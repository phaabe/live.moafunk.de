import { defineConfig, loadEnv, type Plugin } from 'vite';
import { resolve } from 'path';
import { execSync } from 'node:child_process';
import { readdirSync, readFileSync } from 'node:fs';
import vue from '@vitejs/plugin-vue';
import { flowSync } from './src/admin/flow/report';

// A build identity that changes on every deploy. Prefer the git short SHA (stable,
// available in CI); fall back to a build timestamp for detached/no-git builds.
// The Docker build has no .git, so CI passes the commit as GIT_SHA.
function resolveBuildId(): string {
  if (process.env.GIT_SHA) return process.env.GIT_SHA.slice(0, 7);
  try {
    return execSync('git rev-parse --short HEAD', {
      stdio: ['ignore', 'pipe', 'ignore'],
    })
      .toString()
      .trim();
  } catch {
    return `t${Date.now().toString(36)}`;
  }
}

const BUILD_ID = resolveBuildId();

// Emit /version.json so the running page can detect a new deploy and refresh
// stale clients (GitHub Pages caches index.html for 10 min and we can't set
// headers). See src/versionWatcher.ts.
function emitVersionManifest(): Plugin {
  return {
    name: 'emit-version-json',
    generateBundle() {
      this.emitFile({
        type: 'asset',
        fileName: 'version.json',
        source: JSON.stringify({ hash: BUILD_ID }),
      });
    },
  };
}

// Emit admin/flow-sync.json: how this build stands against the pinned Flow Lab
// flow. The backend serves dist/admin at /, so each environment answers on
// /flow-sync.json. See src/admin/flow/README.md.
function emitFlowSync(): Plugin {
  return {
    name: 'emit-flow-sync',
    generateBundle() {
      const dir = resolve(__dirname, 'src/admin/flow');
      const read = (file: string) => JSON.parse(readFileSync(resolve(dir, file), 'utf8'));
      const results = readdirSync(resolve(dir, 'sync'))
        .filter((file) => file.endsWith('.json'))
        .map((file) => read(`sync/${file}`));
      const report = flowSync(
        read('flow.contract.json'),
        read('flow-gaps.json'),
        results,
        BUILD_ID
      );
      this.emitFile({
        type: 'asset',
        fileName: 'admin/flow-sync.json',
        source: JSON.stringify(report, null, 2) + '\n',
      });
    },
  };
}

const BUGDROP_ORIGIN = 'https://bugdrop.neonwatty.workers.dev';
// Repo that feedback issues are filed into. Requires the BugDrop GitHub App
// installed on it. Override per build with VITE_FEEDBACK_WIDGET=other/repo.
const FEEDBACK_REPO = 'phaabe/live.moafunk.de';

// Inject the BugDrop feedback widget (https://github.com/mean-weasel/bugdrop)
// into the admin dashboard — in every environment, production included. Feedback
// becomes a GitHub issue with a screenshot + page/browser context. Emits BugDrop's
// documented synchronous tag — deliberately no async/defer, so the widget can read
// data-repo off its own tag.
//
// Scope: admin SPA (src/admin/index.html) only. The public pages are intentionally
// left untouched, so site visitors never see the widget.
function bugdropFeedbackWidget(repo: string | undefined): Plugin {
  return {
    name: 'bugdrop-feedback-widget',
    transformIndexHtml(html, ctx) {
      if (!repo) return html;
      const isAdmin = ctx.filename.replace(/\\/g, '/').includes('/src/admin/');
      if (!isAdmin) return html;
      return {
        html,
        tags: [
          {
            tag: 'script',
            // Bottom left; src/admin/feedbackWidget.ts shrinks the button to a circle.
            attrs: {
              src: `${BUGDROP_ORIGIN}/widget.js`,
              'data-repo': repo,
              'data-position': 'bottom-left',
            },
            // End of <body>, not <head>: the widget appends its UI to
            // document.body synchronously on load, so body must already exist.
            injectTo: 'body',
          },
        ],
      };
    },
  };
}

export default defineConfig(({ mode }) => {
  // The admin feedback widget is ON by default in every environment. Override the
  // target repo with VITE_FEEDBACK_WIDGET=other/repo, or disable it entirely with
  // VITE_FEEDBACK_WIDGET=off (also: false/none/0). Read from .env files + CLI/env.
  const env = loadEnv(mode, process.cwd(), '');
  const feedbackEnv = env.VITE_FEEDBACK_WIDGET || process.env.VITE_FEEDBACK_WIDGET || '';
  const feedbackOff = ['off', 'false', 'none', '0'].includes(feedbackEnv.toLowerCase());
  const feedbackRepo = feedbackOff ? undefined : feedbackEnv || FEEDBACK_REPO;

  return {
    define: { __BUILD_ID__: JSON.stringify(BUILD_ID) },
    plugins: [vue(), emitVersionManifest(), emitFlowSync(), bugdropFeedbackWidget(feedbackRepo)],
    root: 'src',
    publicDir: '../public',
    build: {
      outDir: '../dist',
      emptyOutDir: true,
      rollupOptions: {
        input: {
          main: resolve(__dirname, 'src/index.html'),
          relisten: resolve(__dirname, 'src/pages/re-listen.html'),
          techrider: resolve(__dirname, 'src/pages/tech-rider.html'),
          unheardform: resolve(__dirname, 'src/pages/unheard-artists-form.html'),
          admin: resolve(__dirname, 'src/admin/index.html'),
        },
      },
    },
    server: {
      port: 3000,
      proxy: {
        '/api': {
          target: 'http://localhost:8000',
          changeOrigin: true,
        },
        '/ws': {
          target: 'ws://localhost:8000',
          ws: true,
        },
        // Download routes (must not conflict with SPA hash routes)
        '^/shows/\\d+/download': {
          target: 'http://localhost:8000',
          changeOrigin: true,
        },
        '^/artists/\\d+/download': {
          target: 'http://localhost:8000',
          changeOrigin: true,
        },
      },
    },
    resolve: {
      alias: {
        '@': resolve(__dirname, 'src'),
        '@admin': resolve(__dirname, 'src/admin'),
        '@shared': resolve(__dirname, 'src/shared'),
      },
    },
  };
});

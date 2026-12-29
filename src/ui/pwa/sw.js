/* Service worker for the board: offline fallback only.
   It never caches HTML, assets or API responses, and never serves a stale page after an update.
   Only navigation requests are intercepted; when the network request fails (the computer cannot be
   reached), it answers with a self-contained offline page. */

const OFFLINE_HTML = `<!DOCTYPE html>
<html lang="ja">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="color-scheme" content="light dark">
<title>adj</title>
<style>
  :root {
    color-scheme: light dark;
    --bg: #f9f9fc;
    --surface: #ffffff;
    --fg: #1a1c20;
    --muted: #44474f;
    --border: #c4c6d0;
    --accent: #005ac1;
    --on-accent: #ffffff;
  }
  @media (prefers-color-scheme: dark) {
    :root {
      --bg: #111318;
      --surface: #1d2024;
      --fg: #e2e2e9;
      --muted: #c4c6d0;
      --border: #44474f;
      --accent: #adc6ff;
      --on-accent: #002e69;
    }
  }
  * { box-sizing: border-box; }
  body {
    margin: 0;
    min-height: 100dvh;
    display: grid;
    place-items: center;
    padding: 24px;
    background: var(--bg);
    color: var(--fg);
    font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, "Hiragino Sans", sans-serif;
  }
  main {
    width: min(100%, 400px);
    padding: 24px;
    border-radius: 16px;
    background: var(--surface);
    border: 1px solid var(--border);
  }
  h1 {
    margin: 0 0 12px;
    font-size: 18px;
    line-height: 1.4;
  }
  p {
    margin: 0 0 20px;
    font-size: 14px;
    line-height: 1.6;
    color: var(--muted);
  }
  button {
    appearance: none;
    border: 0;
    border-radius: 9999px;
    padding: 10px 20px;
    font: inherit;
    font-size: 14px;
    font-weight: 600;
    background: var(--accent);
    color: var(--on-accent);
    cursor: pointer;
  }
</style>
</head>
<body>
  <main>
    <h1>PCに接続できませんでした</h1>
    <p>PC側のサーバーが起動していることと、接続（USB / ワイヤレスデバッグ / adb reverse）を確認してから再読み込みしてください。</p>
    <button type="button" id="reload">再読み込み</button>
  </main>
  <script>
    document.getElementById('reload').addEventListener('click', () => location.reload());
  </script>
</body>
</html>`;

self.addEventListener('install', () => {
  self.skipWaiting();
});

self.addEventListener('activate', (event) => {
  event.waitUntil((async () => {
    if (typeof caches !== 'undefined') {
      const keys = await caches.keys();
      await Promise.all(keys.map((key) => caches.delete(key)));
    }
    await self.clients.claim();
  })());
});

self.addEventListener('fetch', (event) => {
  if (event.request.mode !== 'navigate') return;
  event.respondWith(
    fetch(event.request).catch(() => new Response(OFFLINE_HTML, {
      status: 503,
      headers: {
        'Content-Type': 'text/html; charset=utf-8',
        'Cache-Control': 'no-store',
        'X-Content-Type-Options': 'nosniff',
        'Content-Security-Policy': "frame-ancestors 'none'",
        'X-Frame-Options': 'DENY',
      },
    })),
  );
});

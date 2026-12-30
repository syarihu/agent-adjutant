/* ── Shared browser helpers for on-demand diff syntax highlighting ──────────────────────────────────────────────────────────
   Provides the single on-demand loader for `/vendor/highlight.js` and the active-selection guard shared by
   `task-detail-view.js`, `pr-diff-view.js`, and `question-dialog.js`.
   Loaded after core.js (`BASE`, `TOKEN`) and before `task-detail-view.js` and `pr-diff-view.js`. */

let highlightLoading = null;
let highlightRetryAfter = 0;

/* Load `/vendor/highlight.js` once on demand. Silent on failure so plain diffs stay without errors; retries after 60s. */
function loadHighlightJs(base = BASE) {
  if (typeof window !== 'undefined' && window.hljs) return Promise.resolve(window.hljs);
  if (highlightLoading) return highlightLoading;
  if (Date.now() < highlightRetryAfter) return Promise.resolve(null);
  highlightLoading = new Promise(resolve => {
    const script = document.createElement('script');
    script.src = `${base}/vendor/highlight.js?token=${encodeURIComponent(TOKEN)}`;
    script.onload = () => {
      if (window.hljs) {
        highlightRetryAfter = 0;
        resolve(window.hljs);
        return;
      }
      script.remove();
      highlightLoading = null;
      highlightRetryAfter = Date.now() + 60_000;
      resolve(null);
    };
    script.onerror = () => {
      script.remove();
      highlightLoading = null;
      highlightRetryAfter = Date.now() + 60_000;
      resolve(null);
    };
    document.head.appendChild(script);
  });
  return highlightLoading;
}

/* Return true when the user has a non-collapsed text selection intersecting `node`. */
function selectionIntersectsNode(node) {
  const sel = typeof window !== 'undefined' ? window.getSelection?.() : null;
  if (!sel || sel.isCollapsed || !sel.rangeCount || !node) return false;
  for (let i = 0; i < sel.rangeCount; i++) {
    if (sel.getRangeAt(i).intersectsNode(node)) return true;
  }
  return false;
}

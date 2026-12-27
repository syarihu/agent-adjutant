/* ── A width the person drags: the handle's behaviour ──
   `bindWidthHandle` is used by my-work.js, board.js, board-list.js and side-tools-view.js. Loaded before board.js; it only defines. */

/* A width the person drags from an edge, or moves with the arrow keys, or puts back with a double click. `at` is the
   width the pointer's x asks for; `apply` sets it. `dir` is -1 for an edge on the left of what it widens, where the left arrow widens.
   `min` and `reset` may be functions, for a handle whose range is the one of whatever it widens now (the strip's panels, side-tools-view.js).
   Saved when the pointer is let go. */
function bindWidthHandle(handle, { read, apply: set, min: lo, max, reset: back, at, dir = 1 }) {
  const min = () => (typeof lo === 'function' ? lo() : lo);
  const reset = () => (typeof back === 'function' ? back() : back);
  // A separator that can be focused says where it stands.
  // `reset` may be null (the size the page picks itself): the handle then says the width it has now.
  const apply = w => { set(w); handle.setAttribute('aria-valuenow', String(w ?? read())); };
  handle.setAttribute('aria-valuemin', String(min()));
  handle.setAttribute('aria-valuemax', String(max()));
  handle.setAttribute('aria-valuenow', String(read()));
  const clamp = w => Math.round(Math.max(min(), Math.min(max(), w)));
  handle.addEventListener('pointerdown', e => {
    if (matchMedia('(max-width: 720px)').matches) return;
    e.preventDefault();
    handle.setPointerCapture(e.pointerId);
    document.body.classList.add('wk-dragging');
    // The handle held, for a page with more than one (the columns' and the list's): only it is lit.
    handle.classList.add('dragging');
    const move = ev => apply(clamp(at(ev.clientX)));
    const end = () => {
      handle.classList.remove('dragging');
      handle.removeEventListener('pointermove', move);
      handle.removeEventListener('pointerup', end);
      handle.removeEventListener('pointercancel', end);
      handle.removeEventListener('lostpointercapture', end);
      // A capture lost with no pointerup must not leave the page marked as dragging.
      if (!document.body.classList.contains('wk-dragging')) return;
      document.body.classList.remove('wk-dragging');
      savePrefs();
    };
    handle.addEventListener('pointermove', move);
    handle.addEventListener('pointerup', end);
    handle.addEventListener('pointercancel', end);
    handle.addEventListener('lostpointercapture', end);
  });
  handle.addEventListener('keydown', e => {
    if (e.key !== 'ArrowLeft' && e.key !== 'ArrowRight') return;
    e.preventDefault();
    apply(clamp(read() + (e.key === 'ArrowRight' ? 24 : -24) * dir));
    savePrefs();
  });
  handle.addEventListener('dblclick', () => {
    apply(reset());
    savePrefs();
  });
}

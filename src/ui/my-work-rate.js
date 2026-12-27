/* ── いまの仕事: the rate limits under the list column ──
   `renderWorkRate` draws the work document's `rateLimits` into #wk-rate. Loaded after my-work.js (`wk`, `work`) and my-work-row-html.js (`workPercent`); it only
   defines at load. */

/** What a `pool` of an account's windows is called: Antigravity keeps Gemini models and
 *  third-party models (Claude, GPT and the like) on windows of their own. */
const RATE_POOLS = { gemini: 'Gemini', thirdParty: '他社モデル' };

/* When a rate-limit window resets, in local time: `4:59` for the 5-hour window, `12/9 19:26` for the 7-day one.
   The 5-hour window always resets within five hours, so the time alone stays short and unambiguous even across midnight. */
function workRateResetAt(secs, withDate) {
  const d = new Date(secs * 1000);
  if (Number.isNaN(d.getTime())) return '';
  const time = `${d.getHours()}:${pad2(d.getMinutes())}`;
  return withDate ? `${d.getMonth() + 1}/${d.getDate()} ${time}` : time;
}

function workRateHtml(rl, now) {
  if (!rl) return '';
  const accounts = rl.accounts || [];
  const win = (label, w, withDate) => {
    if (!w || w.usedPercent == null) return '';
    const used = workPercent(w.usedPercent);
    const left = Number.isFinite(w.resetsAt) && Number.isFinite(now) ? w.resetsAt - now : null;
    const at = left != null && left > 0 ? workRateResetAt(w.resetsAt, withDate) : '';
    const shown = left == null ? '' : left <= 0 ? ' · 更新待ち' : at ? ` · ${at}` : '';
    const tipReset = left == null ? '' : left <= 0 ? ' · 更新待ち' : at ? ` · あと${minutesLabel(Math.ceil(left / 60))}でリセット` : '';
    return `<span class="wk-rate-win" title="${esc(`${label}: ${used}% 使用${tipReset}`)}">${esc(label)}<span class="wk-ctx${used >= 90 ? ' crit' : used >= 70 ? ' warn' : ''}"><span class="wk-ctx-bar"><i style="width:${used}%"></i></span>${used}%</span>${esc(shown)}</span>`;
  };
  // An account is named by its directory only when its agent has more than one; agy's two
  // pools (Gemini and third-party models) are two lines of one account.
  const dirsOf = agent => new Set(accounts.filter(x => x.agent === agent).map(x => x.configDir)).size;
  const lines = accounts.map(a => {
    const name = [
      a.agent,
      RATE_POOLS[a.pool] || a.pool,
      dirsOf(a.agent) > 1 ? baseName(a.configDir) || a.configDir : null,
    ].filter(Boolean).join(' · ');
    const wins = win('5時間', a.fiveHour, false) + win('7日', a.sevenDay, true);
    if (!wins) return '';
    const seen = a.lastEventAt != null && now != null ? `最後に聞いたのは${agoLabel(minutesSince(a.lastEventAt, now))}` : '';
    // The name is a line of its own and the windows go under it, so a narrow column never splits
    // one account's windows between the name's line and the next.
    return `<div class="wk-rate-acct" title="${esc(seen)}"><b>${esc(name)}</b><div class="wk-rate-wins">${wins}</div></div>`;
  }).filter(Boolean);
  const error = rl.error ? `<div class="wk-rate-err">${esc(`レート制限を読めません: ${rl.error}`)}</div>` : '';
  return lines.join('') + error;
}

function renderWorkRate() {
  const el = wk('wk-rate');
  if (!el) return;
  const html = work.doc ? workRateHtml(work.doc.rateLimits, work.doc.now) : '';
  if (el.dataset.sig === html) return;
  el.dataset.sig = html;
  el.innerHTML = html;
}

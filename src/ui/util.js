/* Helpers that read nothing but their arguments, and the words for the vocabulary the server
   defines: gate kinds, decisions, worker phases. Loaded first, so every view can use them. */

/* The state the card renderers read when they are not handed one: the page's, or, while a card of another board's gate is
   drawn (`withViewState`, question-dialog.js), that board's, so that a card never mixes in what the page holds of another board. */
let viewData = null;
const stateNow = () => viewData || state;
function withViewState(data, draw) {
  const was = viewData;
  viewData = data;
  try { return draw(); } finally { viewData = was; }
}

const esc = s => String(s ?? '').replace(/[&<>"']/g, c => ({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]));
const stampSecs = stamp => {
  const m = /^(\d{4})(\d{2})(\d{2})T(\d{2})(\d{2})(\d{2})Z$/.exec(stamp || '');
  return m ? Date.UTC(+m[1], +m[2] - 1, +m[3], +m[4], +m[5], +m[6]) / 1000 : null;
};
const updatedMs = t => { const s = stampSecs(t?.updatedAt); return s != null ? s * 1000 : Date.now(); };

const pad2 = n => String(n).padStart(2, '0');
const baseName = path => (path || '').split('/').filter(Boolean).pop() || '';
/* True when the main pointer is coarse (e.g. a phone or tablet). Read on demand so a change is picked up at once. */
const isCoarsePointer = () => typeof matchMedia === 'function' && matchMedia('(pointer: coarse)').matches;

const minutesLabel = mins => mins < 1 ? '1分未満' : mins < 60 ? `${mins}分` : mins < 1440 ? `${Math.floor(mins / 60)}時間` : `${Math.floor(mins / 1440)}日`;
/* Minutes since something → 「たった今」「4分前」「2時間前」「3日前」. Floors, like minutesLabel. */
const agoLabel = mins => mins < 1 ? 'たった今' : `${minutesLabel(mins)}前`;
/* What minutesLabel and agoLabel print in a sentence ("たった今", "5分前", "2時間前から", "3日待ち"). The 前 or 待ち is
   taken with the number, so "たった今から" and "1分前から" come out alike, and a count such as "5 files" or "PR #57"
   is not taken for a time. */
// Accepted trade-off: text of the task that reads like a time is taken for time passing, so an edit that changes only such a
// phrase is not marked (the card is still redrawn).
const REL_TIME_RE = /たった今|(?:1分未満|\d+(?:分|時間|日))(?:前|待ち)/g;
/* The markup with its relative times made alike, to tell a change of content from time passing. */
const timeFree = html => String(html).replace(REL_TIME_RE, '·');
/* Whole minutes from `secs` to `nowSecs`, never below 0. The caller passes its own clock. */
const minutesSince = (secs, nowSecs) => Math.max(0, Math.floor((nowSecs - secs) / 60));

function sinceLabel(secs) {
  if (secs == null) return '';
  return agoLabel(minutesSince(secs, Date.now() / 1000));
}

/* `20260922T041233Z` → 「4分前」. The stamp is UTC and says so; the reader wants neither. */
function ago(stamp) {
  const secs = stampSecs(stamp);
  if (secs == null) return stamp || '';
  return agoLabel(minutesSince(secs, Date.now() / 1000));
}

/* What a task can be parked for, in the words the page uses; the ids are `task::PARK_REASONS`, the server's. A reason
   this page does not know (written by a newer binary) is shown as it was written. */
const PARK_REASON_LABEL = { pdm: 'PdM の確認待ち', design: 'デザイナーの確認待ち', review: 'エンジニアのレビュー待ち', 'merge-timing': 'マージのタイミング待ち', other: 'その他' };
const parkLabel = p => PARK_REASON_LABEL[p?.reason] || p?.reason || '';
/* The park of a task as the page reads it: none once the task is finished, whatever is left on the record. */
const parkOf = t => t?.parked?.reason && t.status !== 'done' && t.status !== 'cancelled' ? t.parked : null;
/* 「PdM の確認待ち（資料を待つ）」 */
const parkText = p => `${parkLabel(p)}${p?.text ? `（${p.text}）` : ''}`;

/* `[text](https://address)` as a link, exactly as `text.replace(/\[([^\]]+)\]\((https?:\/\/[^\s)]+)\)/g, '<a href="$2" target="_blank" rel="noopener
   noreferrer">$1</a>')` does it, without a regular expression: that one looks for the `]` and the end of the address again from every `[`, so a line
   of unmatched `[` takes time in proportion to its square. Here the next `]` and the next white space or `)` are found for every position in one
   pass backwards, and the line is read once from the left. At a `[` the text runs to the next `]` (it may hold a `[`) and is not empty, `(` and
   `http://` or `https://` follow, then an address that is not empty and runs to the next white space or `)`, which has to be a `)`. A link
   goes on being looked for after it, and a `[` that is no link is left as it is. */
function mdLinks(text) {
  if (!text.includes('[')) return text;
  const n = text.length;
  const closeAt = new Int32Array(n + 1);
  const stopAt = new Int32Array(n + 1);
  closeAt[n] = n;
  stopAt[n] = n;
  for (let i = n - 1; i >= 0; i--) {
    const c = text[i];
    closeAt[i] = c === ']' ? i : closeAt[i + 1];
    stopAt[i] = c === ')' || /\s/.test(c) ? i : stopAt[i + 1];
  }
  let out = '';
  let from = 0;
  let i = 0;
  while (i < n) {
    if (text[i] !== '[') { i++; continue; }
    const close = closeAt[i + 1];
    let end = -1;
    if (close < n && close > i + 1 && text[close + 1] === '(') {
      const start = close + 2;
      const rest = text.startsWith('https://', start) ? start + 8 : text.startsWith('http://', start) ? start + 7 : -1;
      if (rest >= 0) {
        const stop = stopAt[rest];
        if (stop < n && stop > rest && text[stop] === ')') end = stop;
      }
    }
    if (end < 0) { i++; continue; }
    out += `${text.slice(from, i)}<a href="${text.slice(close + 2, end)}" target="_blank" rel="noopener noreferrer">${text.slice(i + 1, close)}</a>`;
    i = end + 1;
    from = i;
  }
  return out + text.slice(from);
}

/* A bare `http://` or `https://` address in escaped HTML made into a link that opens outside the board. Only the text between tags is read:
   a tag, and what an `<a>` or a `<code>` holds (a code span, a code block, a link already made from `[text](url)`), are kept as they are. The
   address runs over the characters an address is written with in ASCII (`&amp;` stands for `&`; `&lt;`, `&quot;` and `&#39;` end it, as a
   character outside ASCII does, so the Japanese full stop or a closing bracket right after it is not taken). A `.`, `,`, `:`, `;`, `!` or
   `?` at its end, and a `)` or `]` there that closes nothing opened inside it, end the sentence rather than the address and are left out. */
const AUTO_LINK_SKIP_RE = /(<a\b[^>]*>[\s\S]*?<\/a>|<code\b[^>]*>[\s\S]*?<\/code>|<[^>]*>)/;
const AUTO_LINK_URL_RE = /(?<![A-Za-z0-9])https?:\/\/(?:[A-Za-z0-9\-._~:/?#[\]@!$*+,;=%()]|&amp;)+/g;
// The brackets are counted once and the end walked back in one pass, so a long run of `)` costs no more than its length. The `;` of a
// trailing `&amp;` belongs to the `&`, not to the sentence.
function mdAutoLinkTrim(url) {
  const count = c => url.split(c).length - 1;
  const left = { ')': count(')') - count('('), ']': count(']') - count('[') };
  let end = url.length;
  for (;;) {
    const last = url[end - 1];
    if (last === ';' && url.endsWith('&amp;', end)) return url.slice(0, end);
    if ('.,:;!?'.includes(last)) { end--; continue; }
    if (left[last] > 0) { left[last]--; end--; continue; }
    return url.slice(0, end);
  }
}
function mdAutoLinks(html) {
  if (!html.includes('http')) return html;
  return html.split(AUTO_LINK_SKIP_RE).map((part, i) => i % 2 ? part : part.replace(AUTO_LINK_URL_RE, (found) => {
    const url = mdAutoLinkTrim(found);
    if (!/^https?:\/\/[A-Za-z0-9]/.test(url)) return found;
    return `<a href="${url}" target="_blank" rel="noopener noreferrer">${url}</a>${found.slice(url.length)}`;
  })).join('');
}

/* Whether `raw` closes a fenced code block opened with `n` backticks: a run of at least as many and nothing else, as CommonMark has it. */
function mdFenceCloses(raw, n) {
  const m = /^[ \t]*(`{3,})[ \t]*$/.exec(raw);
  return !!m && m[1].length >= n;
}

/* The line that opens a fenced code block, as `[line, indent, language, backticks]`, or null: three or more backticks, then a language and anything
   else but another backtick (```x``` at the start of a line is an inline code span). Matched in steps, so a long line is scanned once. */
function mdFenceOpen(raw) {
  const m = /^([ \t]*)(`{3,})/.exec(raw);
  if (!m) return null;
  const rest = raw.slice(m[0].length);
  if (rest.includes('`')) return null;
  return [raw, m[1], /^\w*/.exec(rest)[0], m[2].length];
}

/* A code line with the fence's indent (`cols` columns, a tab counting as four, as for lists) taken off its start. Only what the indent
   takes changes: the rest of the line, its tabs included, is kept as written, and a tab cut in two leaves its other columns as spaces. */
function mdUnindent(raw, cols) {
  let i = 0;
  let taken = 0;
  while (taken < cols && i < raw.length && (raw[i] === ' ' || raw[i] === '\t')) {
    taken += raw[i] === '\t' ? 4 : 1;
    i++;
  }
  return ' '.repeat(Math.max(0, taken - cols)) + raw.slice(i);
}

/* The cells of a table row without its outer pipes, as GitHub reads them: `\|` is a pipe inside a cell (written back as `|`, also inside a
   code span), and every other pipe ends the cell. */
function mdCells(inner) {
  return inner.split(/(?<!\\)\|/).map(cell => cell.replace(/\\\|/g, '|'));
}

/* Render markdown into safe HTML: headings (H1-H5), code blocks, tables, lists, blockquotes,
   horizontal rules, links, and inline decorations (bold, italic, strikethrough, inline code).
   Escaping happens before parsing so untrusted HTML is never executed.
   `opts.labelItems` (off by default, so every other caller draws what it always did) splits a list item that reads `label: text` or
   `**label** text` into a label and a description on its own line, so a list of long explanations does not read as one wall of text.
   `opts.autolink` (off by default) also makes a bare `http://` or `https://` address a link (mdAutoLinks), as a chat message wants. */
function md(src, opts = {}) {
  if (!src) return '';
  const lines = esc(src).split('\n');
  let html = '';
  let inCode = false;
  let codeLang = '';
  let codeIndent = 0;
  let codeTicks = 3;
  let codeContent = [];
  let inTable = false;
  let tableRows = [];
  let listStack = [];
  let currentPara = [];

  function closePara() {
    if (currentPara.length) {
      html += `<p>${currentPara.join('<br>')}</p>`;
      currentPara = [];
    }
  }

  // Each open list is `{ tag, indent }`, and its last item stays open, so that a deeper item opens a list inside it.
  function closeList() {
    closePara();
    html += `</li></${listStack.pop().tag}>`;
  }

  function closeLists() {
    closePara();
    while (listStack.length) closeList();
  }

  // `text` is already escaped. The label is short and plain: one with a sentence end, a code span, a link or a URL in it is a sentence
  // that happens to hold a colon, and `http://...` is a URL, not the label "http". A `.` inside a word (`Node.js`) is not a sentence end.
  // A colon in ASCII needs a space after it. The length is counted on the text as written, not as escaped (`&` is one character).
  function splitLabel(text) {
    const unesc = l => l.replace(/&(amp|lt|gt|quot|#39);/g, (_, e) => ({ amp: '&', lt: '<', gt: '>', quot: '"', '#39': "'" }[e]));
    const plain = l => l.length > 0 && [...unesc(l)].length <= 40 && !/[。！？`\[\]]|[.!?](\s|$)|:\/\//.test(l);
    // The closing `**` has to be followed by a colon or a space, so `**API**s` is a bold word, not a label; the text after it must not
    // be empty or start with a colon. A colon inside the bold text (`**src/x.js:64**`, `**Risk: data loss** occurs`) means the bold is
    // not a label, so the item is left whole.
    let m = /^\*\*([^*]+?)[:：]?\*\*(?:\s*[:：]\s*|\s+)(?![:：])(\S.*)$/.exec(text);
    if (m && !/[:：]/.test(m[1]) && plain(m[1].trim())) return [m[1].trim(), m[2]];
    m = /^([^:：]+?)(?::\s+|：\s*)(?![:：])(\S.*)$/.exec(text);
    // A `*` or `~` in the plain label is emphasis or strikethrough opened and not closed there (`**Risk: data loss**`, `~~Risk: x~~`), so
    // it is not a label; `_` is left alone, as it is in identifiers.
    return m && !/[*~]/.test(m[1]) && plain(m[1].trim()) ? [m[1].trim(), m[2]] : null;
  }

  // An item `indent` columns in: an item two or more columns deeper than the open one starts a list inside it, a shallower one closes
  // the lists it is not nested in, and one at the open list's depth is its sibling (a list of the other kind there takes its place).
  function listItem(indent, tag, text, start = 1) {
    closePara();
    closeTable();
    // A shallower item closes the deeper lists, down to the one it is still nested in (or the outermost).
    while (listStack.length > 1 && listStack[listStack.length - 1].indent > indent && indent < listStack[listStack.length - 2].indent + 2) closeList();
    const top = listStack[listStack.length - 1];
    if (top && indent < top.indent + 2 && top.tag === tag) {
      // The list's depth is its latest item's, so an item under this one nests by this one's indent.
      top.indent = indent;
      html += '</li>';
    } else {
      if (top && indent < top.indent + 2) closeList();
      listStack.push({ tag, indent });
      // A numbered list that starts again after a paragraph keeps its numbers (`2.` after a break is the second item, not a first).
      html += tag === 'ol' && start !== 1 ? `<ol start="${start}">` : `<${tag}>`;
    }
    const parts = opts.labelItems ? splitLabel(text) : null;
    html += parts
      ? `<li class="qc-li-label-item"><span class="qc-li-label">${inlineMd(parts[0])}</span><span class="qc-li-desc">${inlineMd(parts[1])}</span>`
      : `<li>${inlineMd(text)}`;
  }

  // The columns a line is indented by, a tab counting as four.
  const indentOf = s => s.replace(/\t/g, '    ').length;
  const LIST_ITEM = /^(\s*)(?:[-*+]|\d+\.)\s+/;

  function closeTable() {
    if (!inTable) return;
    inTable = false;
    if (tableRows.length === 0) return;
    html += '<table>';
    let startIdx = 0;
    if (tableRows.length >= 2 && tableRows[1].every(cell => /^:?-+:?$/.test(cell.trim()))) {
      html += '<thead><tr>' + tableRows[0].map(c => `<th>${inlineMd(c.trim())}</th>`).join('') + '</tr></thead>';
      startIdx = 2;
    }
    if (startIdx < tableRows.length) {
      html += '<tbody>';
      for (let i = startIdx; i < tableRows.length; i++) {
        html += '<tr>' + tableRows[i].map(c => `<td>${inlineMd(c.trim())}</td>`).join('') + '</tr>';
      }
      html += '</tbody>';
    }
    html += '</table>';
    tableRows = [];
  }

  function closeAll() {
    closePara();
    closeLists();
    closeTable();
  }

  function inlineMd(text) {
    return mdLinks(text
      .replace(/`([^`]+)`/g, '<code>$1</code>')
      .replace(/\*\*([^*]+)\*\*/g, '<b>$1</b>')
      .replace(/\*([^*]+)\*/g, '<i>$1</i>')
      .replace(/~~([^~]+)~~/g, '<del>$1</del>'));
  }

  let nonBlank = -1;
  for (let idx = 0; idx < lines.length; idx++) {
    const raw = lines[idx];

    // Fenced code blocks
    // A fence may be indented, as one inside a list item is: an indented one stays in the open list (its item holds the block), and
    // its lines lose the fence's indent.
    const codeMatch = inCode ? null : mdFenceOpen(raw);
    if (codeMatch) {
      codeIndent = indentOf(codeMatch[1]);
      codeTicks = codeMatch[3];
      if (codeIndent > 0 && listStack.length) { closePara(); closeTable(); }
      else closeAll();
      inCode = true;
      codeLang = codeMatch[2] || '';
      codeContent = [];
      continue;
    } else if (inCode && mdFenceCloses(raw, codeTicks)) {
      inCode = false;
      html += `<pre><code class="${codeLang}">${codeContent.join('\n')}</code></pre>`;
      continue;
    }
    if (inCode) {
      codeContent.push(mdUnindent(raw, codeIndent));
      continue;
    }

    // Table rows
    const isTableRow = raw.trim().startsWith('|') && raw.trim().endsWith('|');
    if (isTableRow) {
      if (!inTable) {
        closeAll();
        inTable = true;
      }
      const cells = mdCells(raw.trim().slice(1, -1));
      tableRows.push(cells);
      continue;
    } else if (inTable) {
      closeTable();
    }

    // Headings
    let m;
    if ((m = raw.match(/^####\s+(.*)$/))) {
      closeAll();
      html += `<h5>${inlineMd(m[1])}</h5>`;
      continue;
    }
    if ((m = raw.match(/^###\s+(.*)$/))) {
      closeAll();
      html += `<h5>${inlineMd(m[1])}</h5>`;
      continue;
    }
    if ((m = raw.match(/^##\s+(.*)$/))) {
      closeAll();
      html += `<h4>${inlineMd(m[1])}</h4>`;
      continue;
    }
    if ((m = raw.match(/^#\s+(.*)$/))) {
      closeAll();
      html += `<h3>${inlineMd(m[1])}</h3>`;
      continue;
    }

    // Horizontal rule
    if (/^(\*\*\*|---|___)$/.test(raw.trim())) {
      closeAll();
      html += '<hr>';
      continue;
    }

    // Blockquote
    if ((m = raw.match(/^(?:&gt;|>)\s*(.*)$/))) {
      closeAll();
      html += `<blockquote><p>${inlineMd(m[1])}</p></blockquote>`;
      continue;
    }

    // Bullet list
    if ((m = raw.match(/^(\s*)([-*+])\s+(.*)$/))) {
      listItem(indentOf(m[1]), 'ul', m[3]);
      continue;
    }

    // Numbered list
    if ((m = raw.match(/^(\s*)(\d+)\.\s+(.*)$/))) {
      listItem(indentOf(m[1]), 'ol', m[3], m[2].length <= 9 ? Number(m[2]) : 1);
      continue;
    }

    // Blank line terminates paragraphs/blocks, but not a list whose next item follows it.
    if (!raw.trim()) {
      // The next line with something on it, found by index (no copy of the rest of the lines), and remembered while the blank lines go by, so
      // a long run of them is scanned once.
      if (listStack.length && nonBlank <= idx) {
        nonBlank = idx + 1;
        while (nonBlank < lines.length && !lines[nonBlank].trim()) nonBlank++;
      }
      const next = listStack.length && nonBlank < lines.length ? lines[nonBlank] : undefined;
      if (next && LIST_ITEM.test(next)) closePara();
      else closeAll();
      continue;
    }

    // Paragraph text line
    currentPara.push(inlineMd(raw));
  }

  // A fence left open (a message cut short) is drawn where it began, inside its list item when it is in one.
  if (inCode) html += `<pre><code class="${codeLang}">${codeContent.join('\n')}</code></pre>`;
  closeAll();
  return opts.autolink ? mdAutoLinks(html) : html;
}

/* What md() would draw, as plain text for places that show one line: the markers it reads are dropped, lines that only
   frame something (fences, table separators, rules) become blank. Not HTML: escape where drawn. */
function mdPlain(src) {
  let inCode = false;
  let ticks = 3;
  return String(src ?? '').split('\n').map(raw => {
    if (inCode && mdFenceCloses(raw, ticks)) { inCode = false; return ''; }
    const open = inCode ? null : mdFenceOpen(raw);
    if (open) { inCode = true; ticks = open[3]; return ''; }
    if (inCode) return raw;
    const t = raw.trim();
    if (/^(\*\*\*|---|___)$/.test(t)) return '';
    let line = raw;
    if (t.startsWith('|') && t.endsWith('|')) {
      const cells = mdCells(t.slice(1, -1)).map(c => c.trim());
      if (cells.every(c => /^:?-+:?$/.test(c))) return '';
      line = cells.join(' · ');
    } else {
      line = line.replace(/^#{1,4}\s+/, '').replace(/^>\s*/, '').replace(/^(\s*)[-*+]\s+/, '$1');
    }
    // Code spans are set aside, not split off, so a marker around one (**`x`**) still pairs up, and what is inside
    // them is kept as written. A NUL already in the message is dropped so it cannot pass for a placeholder.
    const codes = [];
    return line.replace(/\u0000/g, '').replace(/`([^`]+)`/g, (_, c) => `\u0000${codes.push(c) - 1}\u0000`)
      .replace(/\*\*([^*]+)\*\*/g, '$1').replace(/\*([^*]+)\*/g, '$1').replace(/~~([^~]+)~~/g, '$1')
      .replace(/\[([^\]]+)\]\(https?:\/\/[^\s)]+\)/g, '$1')
      .replace(/\u0000(\d+)\u0000/g, (_, i) => codes[i]);
  }).join('\n');
}

/* `20260922T041233Z` in the reader's own time: 9/22 13:12. */
function when(stamp) {
  const secs = stampSecs(stamp);
  if (secs == null) return stamp || '';
  const d = new Date(secs * 1000);
  return `${d.getMonth() + 1}/${d.getDate()} ${pad2(d.getHours())}:${pad2(d.getMinutes())}`;
}

/* A URL a link may point at: http or https only. The issue URL is typed into a form and
   stored as given, and `esc` keeps it from breaking the markup but not from being a
   `javascript:` link. */
const httpUrl = u => /^https?:\/\//i.test(u || '') ? u : null;

/* The siblings `child` comes after without being stacked on them (the board's `after` and `afterHub`, side by side), as
   their titles in the order the hub wrote them. `titleOf` lets a caller give a title it knows better than the group's. */
function afterTitlesOf(children, child, titleOf = c => c.title) {
  return (child?.after || [])
    .map((id, i) => {
      const sib = (children || []).find(c => c.id === id && c.hub === child.afterHub?.[i]);
      return sib ? (titleOf(sib) || `#${sib.id}`) : null;
    })
    .filter(Boolean);
}
/* Those titles as one phrase, 「API」の後; empty when there are none. */
function afterText(titles) {
  return titles.length ? `${titles.map(t => `「${t}」`).join('')}の後` : '';
}

/* What `adj phase --set` writes, in the words a card shows. */
const PHASE_LABEL = { plan:'計画', implement:'実装', 'self-review':'セルフレビュー', verify:'動作確認',
                      pr:'PR', 'pr-bots':'bot待ち', review:'レビュー対応', report:'報告', merge:'マージ待ち' };

/* Gate kinds take categorical slots in a fixed order, never cycled. Each one ships with a
   label beside the dot: the colour is a landmark, never the carrier. */
const KINDS = {
  plan:     ['設計レビュー',  '#2a78d6'],
  diff:     ['コードレビュー','#eb6834'],
  verify:   ['動作確認',      '#1baf7a'],
  result:   ['調査報告',      '#e87ba4'],
  dispatch: ['着手確認',      '#4a3aa7'],
  issue:    ['起票の確認',    '#eda100'],
  question: ['質問',          '#52514e'],
  relay:    ['Jules に回す指摘','#0f8a9d'],
};
const kindOf = k => KINDS[k] || [k, '#898781'];

/* The plan gate or record a task is being worked to: the one a person approved or, for a task that
   stops at none (nobody approves anything), the latest plan its worker kept as a record.
   `approvedPlan` is only ever set by an approval, so reading it alone leaves such a task with no
   plan. This is the gate's own copy, what the person was shown and answered. The plan of record
   is the task's `plan`, which the board's overview reads first; this is what it falls back on for
   a task written before there was one, and what the question dialogs quote. */
const planOfTask = task => task?.approvedPlan
  || (task?.records || []).filter(r => r.kind === 'plan' && r.wait === false)
    .sort((a, b) => (a.openedAt || '').localeCompare(b.openedAt || '') || (+(/-(\d+)$/.exec(a.id)?.[1] || 1)) - (+(/-(\d+)$/.exec(b.id)?.[1] || 1)))
    .pop()
  || null;

/* What each gate decision is called on a button, wherever it is drawn. A kind overrides only
   where the decision means something different for it. */
const DECISION_LABEL = { approve:'承認する', changes:'差し戻す', reject:'見送る', ack:'了解', ask:'追加で聞く', task:'これをタスクにする', answer:'答える' };
const DECISION_LABEL_OF_KIND = {
  dispatch: { approve:'着手する' },
  issue:    { approve:'着手する' },
  verify:   { approve:'確認した', changes:'直してほしい' },
  result:   { ack:'分かった', ask:'続けて聞く' },
};
const decisionLabel = (decision, kind) =>
  DECISION_LABEL_OF_KIND[kind]?.[decision] || DECISION_LABEL[decision] || decision;

/* The question card's buttons (question-card.js): the one that carries on, by the kind of the gate, when it has no choices of its own,
   and the one that sends it back. [decision, label]; a decision that is not in the gate's `options` is not drawn. */
const QC_PRIMARY_OF_KIND = {
  plan: ['approve', 'この計画で進める'],
  diff: ['approve', 'PR にする'],
  verify: ['approve', '確認した'],
  dispatch: ['approve', '着手する'],
  issue: ['approve', '起票する'],
  relay: ['approve', 'Jules に回す'],
  result: ['ack', '分かった（閉じる）'],
  question: ['answer', '答える'],
};
/* `result` is told apart by whether it has choices: 「もう少し調べて」 when it has, 「続けて聞く」 when it has none. */
const QC_SENDBACK_OF_KIND = {
  plan: ['changes', '計画を直してほしい'],
  diff: ['changes', '直してほしい'],
  verify: ['changes', '直してほしい'],
  dispatch: ['changes', '直す'],
  issue: ['changes', '直す'],
  relay: ['changes', '直す'],
  result: ['ask', '続けて聞く'],
};
const QC_RESULT_ASK_WITH_CHOICES = 'もう少し調べて';

const DECISION = { approve:'承認した', changes:'差し戻した', reject:'見送った', choice:'案を選んだ',
                   ack:'了解した', ask:'追加で聞いた', task:'タスクにした', answer:'答えた', closed:'解決済みとして閉じた', terminal:'ターミナルで答えた' };

/* What an answer that carries the points a person chose from a read-through of the task's PR (`handoff`: { pr, sha, count, overall })
   says, wherever the answers are listed: how many went to the worker, and the comment on the whole when it did too. */
const handoffText = h => (Number(h?.count) > 0
  ? `AI 下読みの指示 ${Number(h.count)} 件を worker に渡した${h?.overall ? '・全体のコメントも' : ''}`
  : 'AI 下読みから全体のコメントを worker に渡した');
/* What was sent, folded: the comment of the answer is the message the worker read, one point to a heading. */
const handoffDetailsHtml = comment => comment
  ? `<details class="handoff"><summary>渡した内容</summary><div class="who" style="white-space:pre-wrap">${esc(comment)}</div></details>` : '';

/* The lines of a diff as the page draws them: headers, additions and deletions told apart. Escaped. */
const renderDiff = d => esc(d).split('\n').map(l => {
  const cls = l.startsWith('+++') || l.startsWith('---') || l.startsWith('@@') ? 'h'
            : l.startsWith('+') ? 'a' : l.startsWith('-') ? 'd' : '';
  return `<div class="${cls}">${l || ' '}</div>`;
}).join('');

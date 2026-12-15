/* ── Persona: the name and icon adjutant gave a session while persona mode is on ──────────────────────
   The server sends `persona {key, name, nameEn, icon}` on a row, a hub and an inbox item, and nothing while the mode is off. A built-in icon is
   a shape and a colour, drawn here as inline SVG with no face and no letters, so it reads as a mark and not as a person. A custom one is an image
   of the person's own folder, `{url}` under /api/personas/icon/, which the board serves only for a file of its pool; the url is checked
   for that prefix before it goes into an `<img>`. The icon is decoration (`aria-hidden`): the name beside it is the text. It is a label
   adjutant picked, not a GitHub user, and the tooltip says so. Everything that came from the server goes through `esc`. */
const PERSONA_TIP = 'adjutant が付けた呼び名です（GitHub のユーザーではありません）';
const PERSONA_ICON_PREFIX = '/api/personas/icon/';
const PERSONA_COLORS = {
  red: '#e5484d', orange: '#f76b15', yellow: '#f5c400', green: '#30a46c', teal: '#12a594',
  blue: '#3e63dd', indigo: '#6e56cf', purple: '#ab4aba', pink: '#d6409f', brown: '#a18072',
};
const PERSONA_SHAPES = {
  circle: '<circle cx="8" cy="8" r="7"/>',
  triangle: '<polygon points="8,1.5 15,14 1,14"/>',
  square: '<rect x="2" y="2" width="12" height="12" rx="1.5"/>',
  diamond: '<polygon points="8,1 15,8 8,15 1,8"/>',
  hexagon: '<polygon points="8,1 14.5,4.5 14.5,11.5 8,15 1.5,11.5 1.5,4.5"/>',
};

/* Whether `url` is the icon route with one key after it, in the shapes the server makes: `file:` and a plain file name (ASCII
   letters, digits, `.`, `_` and `-`, not starting with a dot, as `plain_file_name` in registry/persona/custom.rs has it), or
   `builtin:` and a number. A name with `..` inside it is a name; a separator, a query or a name that starts with a dot is not. */
function personaIconUrlOk(url) {
  if (!url.startsWith(PERSONA_ICON_PREFIX)) return false;
  return /^(file:[A-Za-z0-9_-][A-Za-z0-9._-]{0,99}|builtin:[0-9]{1,3})$/.test(url.slice(PERSONA_ICON_PREFIX.length));
}

/* The icon, or '' for one this page does not know how to draw. `token` is the board's, which an image request cannot send as a header. */
function personaIconHtml(persona, token = '') {
  const icon = persona?.icon;
  if (!icon || typeof icon !== 'object') return '';
  if (typeof icon.url === 'string') {
    if (!personaIconUrlOk(icon.url)) return '';
    const src = icon.url + (token ? `?token=${encodeURIComponent(token)}` : '');
    return `<img class="persona-icon" src="${esc(src)}" alt="" aria-hidden="true" width="20" height="20" loading="lazy">`;
  }
  const shape = Object.hasOwn(PERSONA_SHAPES, icon.shape) ? PERSONA_SHAPES[icon.shape] : '';
  const color = Object.hasOwn(PERSONA_COLORS, icon.color) ? PERSONA_COLORS[icon.color] : '';
  if (!shape || !color) return '';
  return `<svg class="persona-icon" viewBox="0 0 16 16" width="20" height="20" aria-hidden="true" focusable="false" fill="${color}" stroke="rgba(0,0,0,.28)" stroke-width="1">${shape}</svg>`;
}

/* The name as text, for an aria-label that wraps the title. '' when there is none. */
const personaName = persona => typeof persona?.name === 'string' ? persona.name.trim() : '';

/* The name with its icon, nothing interactive in it, so it sits inside a button. '' when the session has no persona. */
function personaHtml(persona, token = '') {
  const name = personaName(persona);
  if (!name) return '';
  return `<span class="persona" title="${esc(PERSONA_TIP)}">${personaIconHtml(persona, token)}<span class="persona-name">${esc(name)}</span></span>`;
}

/* ` · name` for the end of an aria-label or a tooltip that already names the session; '' for none. */
const personaTip = persona => personaName(persona) ? `（${personaName(persona)}）` : '';

/* The big form on a 「いまの仕事」 row: the icon in a ring that the row's state colours (the stylesheet, by `state`), the status glyph
   (`badge`, markup the caller made, with its own label) as a badge on its corner, and the name under it as text. The icon is decoration
   and the name is what reads, so the row's button keeps its name. '' for a session with no persona: its row is drawn as it was. */
function personaAvatarHtml(persona, badge, token = '', state = '') {
  const name = personaName(persona);
  if (!name) return '';
  return `<span class="wk-ava ${esc(state)}" title="${esc(`${name} — ${PERSONA_TIP}`)}"><span class="wk-ava-ring">${personaIconHtml(persona, token)}${badge}</span><span class="wk-ava-name">${esc(name)}</span></span>`;
}

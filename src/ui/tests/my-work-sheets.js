/* The stylesheets of 「いまの仕事」 as the page joins them: the CSS files of the UI_HTML block in
   src/transport/board_http/assets.rs from my-work.css up to, not including, persona-chat.css. Not a test file. */
const fs = require('node:fs');
const path = require('node:path');

const UI = path.join(__dirname, '..');
const rust = fs.readFileSync(path.join(UI, '..', 'transport', 'board_http', 'assets.rs'), 'utf8');
const block = rust.match(/const UI_HTML\b[^\n]*=\s*concat!\(([\s\S]*?)\n\s*\);/);
if (!block) throw new Error('assets.rs: no `const UI_HTML ... concat!( ... );` block');

const names = [...block[1].matchAll(/^\s*include_str!\("\.\.\/\.\.\/ui\/([^"/\\]+\.css)"\)/gm)].map(m => m[1]);
const first = names.indexOf('my-work.css');
const end = names.indexOf('persona-chat.css');
if (first < 0 || end <= first) throw new Error('assets.rs: my-work.css must be listed, and before persona-chat.css');

module.exports = names.slice(first, end).map(n => fs.readFileSync(path.join(UI, n), 'utf8')).join('');

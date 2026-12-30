# Vendored highlight.js

The board highlights code in diffs using [highlight.js](https://github.com/highlightjs/highlight.js)
from [`@highlightjs/cdn-assets`](https://www.npmjs.com/package/@highlightjs/cdn-assets). The file
here is embedded in the binary with `include_str!` and served at `/vendor/highlight.js` (and
`/b/<slug>/vendor/highlight.js` under the resident server; see `src/transport/board_http/assets.rs`)
by every board, both resident and standalone. Nothing is fetched from a CDN at run time, and no
themes are vendored: token colors are defined in `src/ui/diff-highlight.css` using the board's
design tokens.

| Package | Version | Files used | Tarball | sha256 of the tarball |
| --- | --- | --- | --- | --- |
| `@highlightjs/cdn-assets` | 11.13.0 | `highlight.min.js` | https://registry.npmjs.org/@highlightjs/cdn-assets/-/cdn-assets-11.13.0.tgz | `8e4c711599f5dc4fb4000ab3c3d4fe5ae6d5057405c7e8f99eea7850fa8c3f8c` |

`highlight.min.js` is the browser build from the tarball, byte for byte. It defines the global
`hljs` with the 36 common languages built in, including Rust, JavaScript, TypeScript, CSS,
HTML/XML (`xml`), JSON, TOML (`ini`), YAML, Markdown, Bash (`bash`), Kotlin, Java, Swift and
Python.

`LICENSE` is the `LICENSE` file from the package, verbatim (BSD 3-Clause). The full BSD 3-Clause
license text (copyright, conditions, disclaimer) is also emitted at the top of the served script.

## Updating

1. Pick the version:
   `curl -s https://registry.npmjs.org/@highlightjs/cdn-assets | jq '.["dist-tags"]'`.
2. Download and check the tarball:
   `curl -sLO https://registry.npmjs.org/@highlightjs/cdn-assets/-/cdn-assets-<version>.tgz && shasum -a 256 cdn-assets-<version>.tgz`.
3. Extract it into an empty directory outside the repository, confirm `package/LICENSE` is still
   BSD 3-Clause, and copy `package/highlight.min.js` and `package/LICENSE` over the files here.
4. Update the version and sha256 hash above, then run `node --test src/ui/tests/*.test.js` and
   `cargo test`, and open a diff in the task detail dialog.

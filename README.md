# mdv

Fast Markdown preview for Neovim. A small Rust server renders the page; edits show up as you type.

- Opens in a few milliseconds once the server is running (it starts when you open a markdown file)
- Reuses the preview tab or opens a new one
- Light and dark theme; full width for documents with wide tables
- LaTeX math, highlighted code, tables, task lists, footnotes, alerts; works offline
- Bookmarks on any block, kept in the browser
- File browser for the markdown around the current file
- Links between files, with Back returning to the same scroll position

## Install

Needs Rust and Neovim 0.10 or newer (developed on 0.13). Runs on macOS, Linux and Windows. The server is built from source with `cargo build --release` in the plugin folder.

With [lazy.nvim](https://github.com/folke/lazy.nvim):

```lua
{
  'AbdullahAleiti/mdv.nvim',
  build = 'cargo build --release',
  ft = 'markdown',
  opts = {},
  keys = { { '<leader>mp', '<cmd>MdvPreview<CR>', desc = 'Markdown preview' } },
}
```

From a local clone:

```lua
vim.opt.rtp:prepend('/path/to/mdv.nvim')
require('mdv').setup({})
vim.keymap.set('n', '<leader>mp', '<cmd>MdvPreview<CR>', { desc = 'Markdown preview' })
```

After a rebuild, the next Neovim to connect replaces the running server. On Windows a running program cannot be overwritten, so use `:MdvStop` before rebuilding or updating.

## Commands

| Command | |
|---|---|
| `:MdvPreview` | Preview this file, using the `open` setting |
| `:MdvPreview!` | The same with the other tab mode |
| `:MdvJump` | Scroll the preview to the cursor line |
| `:MdvStop` | Stop the server |

## Options

```lua
require('mdv').setup({
  port = 8799,           -- keep it fixed: bookmarks and theme belong to the address
  open = 'reuse',        -- 'reuse' the preview tab, or 'new' tab every time
  browser = nil,         -- e.g. 'Safari', or 'chrome' on Windows; nil = system default
  theme = 'auto',        -- 'auto' (system), 'light' or 'dark', until toggled in the page
  katex_macros = {},     -- e.g. { ['\\R'] = '\\mathbb{R}' }
  debounce_ms = 30,      -- delay before edits are sent
  autostart = true,      -- start the server when a markdown file is opened
  idle_timeout_min = 30, -- server exits after this long without Neovim or tabs
  binary = nil,          -- path to mdv; nil = target/release/mdv in the plugin folder
})
```

## In the page

| Key | |
|---|---|
| `b` | Bookmark the block under the mouse, or the top one |
| `B` | Show or hide bookmarks |
| `f` | Show or hide the file browser (arrow keys move, `←` goes up) |
| `t` | Switch theme |
| `w` | Full width on or off |

The theme and full width are also in the settings menu (the gear, top right). Full width uses the whole window, for documents with wide tables; it is remembered for each file.

Click a folder in the path at the top to browse it. Folders without markdown in them are left out; where finding that out would take too long, and in the home folder and above, all are listed. Hidden folders are never listed.

A bookmark follows its text when the file is edited. If the text is gone it is shown in italics and leads to its last known line.

Relative links are looked up in the file's folder, then in Neovim's working directory. `.md` may be left out.

## Print and PDF

Printing gives the page as you see it: same theme, fonts and, on A4 or Letter, the same line breaks. The toolbar, panels and bookmark stars are left out. Formulas and tables too wide for the page are shrunk, and long code lines wrap.

## Notes

- With `open = 'reuse'`, macOS asks once for permission to control the browser. It is needed to bring the tab to the front. Firefox does not support this; only its window is raised.
- On Windows and Linux, `open = 'reuse'` updates the existing tab but does not bring the browser to the front.
- On Windows, files on a network path (`\\server\share`) cannot be previewed; map the folder to a drive letter. Opening such paths makes Windows log in to that server, which a hostile document could abuse.
- The server listens on 127.0.0.1 only. Scripts inside markdown files are blocked. Linked HTML files open isolated, without their local stylesheets or images.

## Development

`src/` server, `web/` page, `lua/` and `plugin/` Neovim side. `cargo test` runs everything, including tests against the real binary. `nvim --clean --headless -l tests/nvim.lua` tests the Neovim side with the release build.

## License

MIT. KaTeX, included in `web/vendor/katex`, is also MIT licensed.

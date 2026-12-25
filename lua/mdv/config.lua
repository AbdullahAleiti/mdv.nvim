local M = {}

local windows = vim.fn.has('win32') == 1

M.defaults = {
  port = 8799,           -- keep it fixed: bookmarks and theme belong to the address
  open = 'reuse',        -- 'reuse' the preview tab, or 'new' tab every time
  browser = nil,         -- e.g. 'Safari', or 'chrome' on Windows; nil = system default
  theme = 'auto',        -- 'auto' (system), 'light' or 'dark', until toggled in the page
  katex_macros = {},     -- e.g. { ['\\R'] = '\\mathbb{R}' }
  debounce_ms = 30,      -- delay before edits are sent
  autostart = true,      -- start the server when a markdown file is opened
  idle_timeout_min = 30, -- server exits after this long without Neovim or tabs
  binary = nil,          -- path to mdv; nil = target/release/mdv in the plugin folder
}

M.options = vim.deepcopy(M.defaults)

function M.setup(opts)
  opts = opts or {}
  for key in pairs(opts) do
    -- browser and binary default to nil, so they are not in the table
    if M.defaults[key] == nil and key ~= 'browser' and key ~= 'binary' then
      vim.notify('mdv: unknown option "' .. key .. '"', vim.log.levels.WARN)
    end
  end
  M.options = vim.tbl_extend('force', vim.deepcopy(M.defaults), opts)
  if M.options.open ~= 'reuse' and M.options.open ~= 'new' then
    vim.notify("mdv: open must be 'reuse' or 'new'", vim.log.levels.ERROR)
    M.options.open = 'reuse'
  end
end

function M.binary()
  if M.options.binary then return vim.fs.normalize(M.options.binary) end
  local here = vim.fs.normalize(debug.getinfo(1, 'S').source:sub(2))
  local root = vim.fs.dirname(vim.fs.dirname(vim.fs.dirname(here)))
  return vim.fs.joinpath(root, 'target', 'release', windows and 'mdv.exe' or 'mdv')
end

function M.socket()
  if windows then return [[\\.\pipe\mdv-]] .. M.options.port end
  local cache = vim.env.XDG_CACHE_HOME
  if not cache or cache == '' then cache = vim.fs.joinpath(vim.uv.os_homedir(), '.cache') end
  return vim.fs.joinpath(cache, 'mdv', 'mdv-' .. M.options.port .. '.sock')
end

return M

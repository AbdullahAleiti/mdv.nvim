local config = require('mdv.config')
local client = require('mdv.client')
local M = {}

local previewed = {} -- buffer -> { path, pending }

local function text_of(buf)
  return table.concat(vim.api.nvim_buf_get_lines(buf, 0, -1, false), '\n') .. '\n'
end

local function message(kind, buf)
  return { t = kind, path = previewed[buf].path, text = text_of(buf), cwd = vim.fn.getcwd() }
end

-- Sends the buffer once per debounce_ms at most while it is being edited.
local function changed(buf)
  local state = previewed[buf]
  if not state or state.pending then return end
  state.pending = true
  vim.defer_fn(function()
    state.pending = false
    if previewed[buf] == state and vim.api.nvim_buf_is_loaded(buf) then
      client.send(message('update', buf))
    end
  end, config.options.debounce_ms)
end

local function forget(buf)
  local state = previewed[buf]
  if not state then return end
  previewed[buf] = nil
  client.write({ t = 'close', path = state.path })
end

local track
function track(buf, path)
  if previewed[buf] then
    previewed[buf].path = path
    return
  end
  local state = { path = path }
  previewed[buf] = state
  vim.api.nvim_buf_attach(buf, false, {
    on_lines = function()
      if previewed[buf] ~= state then return true end -- detaches
      changed(buf)
    end,
    on_reload = function() changed(buf) end,
    on_detach = function()
      vim.schedule(function()
        -- `:edit` also detaches; keep following the buffer if it is still there.
        if previewed[buf] ~= state or not vim.api.nvim_buf_is_loaded(buf) then return end
        previewed[buf] = nil
        track(buf, state.path)
        changed(buf)
      end)
    end,
  })
end

-- A restarted server knows nothing about our buffers.
client.on_ready(function()
  for buf in pairs(previewed) do
    if vim.api.nvim_buf_is_loaded(buf) then client.write(message('update', buf)) end
  end
end)

--- Shows the current buffer in the browser.
--- opts.open: 'reuse' or 'new' for this call; opts.invert: the opposite of the setting.
function M.preview(opts)
  opts = opts or {}
  local buf = vim.api.nvim_get_current_buf()
  local path = vim.api.nvim_buf_get_name(buf)
  if vim.bo[buf].filetype ~= 'markdown' or path == '' or vim.bo[buf].buftype ~= '' then
    vim.notify('mdv: not a markdown file', vim.log.levels.WARN)
    return
  end
  local mode = opts.open or config.options.open
  if opts.invert then mode = mode == 'reuse' and 'new' or 'reuse' end
  track(buf, path)
  local msg = message('open', buf)
  msg.reuse = mode == 'reuse'
  msg.browser = config.options.browser
  client.send(msg)
end

--- Scrolls the preview to the cursor line.
function M.jump()
  local state = previewed[vim.api.nvim_get_current_buf()]
  if not state then
    vim.notify('mdv: this file is not being previewed', vim.log.levels.WARN)
    return
  end
  client.send({ t = 'cursor', path = state.path, line = vim.api.nvim_win_get_cursor(0)[1] })
end

--- Stops the server. It starts again with the next preview.
function M.stop()
  previewed = {}
  client.stop()
end

function M.setup(opts) config.setup(opts) end

vim.api.nvim_create_autocmd({ 'BufUnload' }, {
  group = vim.api.nvim_create_augroup('mdv_buffers', {}),
  callback = function(ev) vim.schedule(function()
    if not vim.api.nvim_buf_is_loaded(ev.buf) then forget(ev.buf) end
  end) end,
})

return M

-- Connection to the preview server, starting it when needed. Never blocks the editor.
local config = require('mdv.config')
local M = {}

local RETRY_MS, GIVE_UP_MS = 5, 3000

local pipe       -- open connection
local ready = false -- the server has answered our hello
local connecting = false
local queue = {} -- messages waiting for the connection
local on_ready   -- called after every (re)connect
local problem    -- stderr of a server that failed to start

local function notify(msg, level)
  vim.schedule(function() vim.notify('mdv: ' .. msg, level or vim.log.levels.ERROR) end)
end

local function drop()
  if pipe and not pipe:is_closing() then pipe:close() end
  pipe, ready = nil, false
end

local function spawn()
  local bin = config.binary()
  if vim.fn.executable(bin) == 0 then
    notify('server binary not found at ' .. bin .. '\nRun `cargo build --release` in the plugin folder.')
    return false
  end
  problem = nil
  local o = config.options
  vim.system({
    bin, 'serve', '--socket', config.socket(), '--port', tostring(o.port),
    '--idle-timeout', tostring(o.idle_timeout_min),
  }, { detach = true, stdin = false, stdout = false, text = true }, function(r)
    if r.code ~= 0 then problem = vim.trim(r.stderr or '') end
  end)
  return true
end

local handlers = {
  error = function(m) notify(m.message) end,
  -- The binary was rebuilt; that server is exiting, so start the new one.
  stale = function()
    drop()
    vim.defer_fn(function() M.start() end, 50)
  end,
  hello = function()
    ready = true
    if on_ready then on_ready() end
    for _, m in ipairs(queue) do M.write(m) end
    queue = {}
  end,
}

local function on_connected(p)
  pipe, connecting = p, false
  local rest = ''
  p:read_start(function(err, data)
    if err or not data then
      if pipe == p then drop() elseif not p:is_closing() then p:close() end
      return
    end
    rest = rest .. data
    while true do
      local line, tail = rest:match('^([^\n]*)\n(.*)$')
      if not line then break end
      rest = tail
      local ok, msg = pcall(vim.json.decode, line)
      if ok and handlers[msg.t] then vim.schedule(function() handlers[msg.t](msg) end) end
    end
  end)
  local macros = config.options.katex_macros
  -- An empty Lua table would be sent as a JSON list.
  if type(macros) ~= 'table' or next(macros) == nil then macros = nil end
  M.write({ t = 'hello', theme = config.options.theme, macros = macros })
end

--- Connects, starting the server if nothing is listening.
function M.start()
  if pipe or connecting then return end
  connecting = true
  local socket, started, spawned = config.socket(), vim.uv.now(), false
  local function attempt()
    local p = assert(vim.uv.new_pipe(false))
    p:connect(socket, function(err)
      if not err then
        vim.schedule(function() on_connected(p) end)
        return
      end
      p:close()
      vim.schedule(function()
        if not spawned then
          spawned = true
          if not spawn() then
            connecting, queue = false, {}
            return
          end
        elseif problem or vim.uv.now() - started > GIVE_UP_MS then
          -- Another Neovim may have won the race to start it; then connecting works.
          if not problem or vim.uv.now() - started > 500 then
            connecting, queue = false, {}
            notify('server did not start' .. (problem and (': ' .. problem) or ''))
            return
          end
        end
        vim.defer_fn(attempt, RETRY_MS)
      end)
    end)
  end
  attempt()
end

function M.write(msg)
  if not pipe then return end
  pipe:write(vim.json.encode(msg) .. '\n', function(err)
    if err then vim.schedule(drop) end
  end)
end

--- Sends now, or as soon as the server is up.
function M.send(msg)
  if ready then return M.write(msg) end
  queue[#queue + 1] = msg
  M.start()
end

function M.on_ready(fn) on_ready = fn end

--- Stops the server if one is running; does not start one just to stop it.
function M.stop()
  queue = {}
  if pipe then return M.write({ t = 'stop' }) end
  local p = assert(vim.uv.new_pipe(false))
  p:connect(config.socket(), function(err)
    if err then return p:close() end
    p:write('{"t":"stop"}\n', function() p:close() end)
  end)
end

return M

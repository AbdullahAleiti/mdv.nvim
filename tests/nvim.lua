-- End to end from Neovim: nvim --clean --headless -l tests/nvim.lua (needs the release build)
local root = vim.fs.dirname(vim.fs.dirname(vim.fs.normalize(vim.fn.fnamemodify(debug.getinfo(1, 'S').source:sub(2), ':p'))))
local windows = vim.fn.has('win32') == 1
local port = 18790
vim.env.MDV_OPEN_CMD = windows and 'cmd' or 'true' -- instead of a browser
vim.env.XDG_CACHE_HOME = vim.fn.tempname()
vim.opt.rtp:prepend(root)
vim.cmd.runtime('plugin/mdv.lua')
vim.cmd.filetype('on')

local notes = {}
vim.notify = function(m) notes[#notes + 1] = m end
local function check(name, ok)
  io.stdout:write((ok and 'ok   ' or 'FAIL ') .. name .. '\n')
  if not ok then
    io.stdout:write(vim.inspect(notes) .. '\n')
    pcall(vim.cmd, 'MdvStop')
    vim.wait(300)
    os.exit(1)
  end
end

local dir = vim.fs.normalize(vim.fn.tempname())
vim.fn.mkdir(dir, 'p')
local file = dir .. '/ü note.md'
vim.fn.writefile({ '# On disk' }, file)
local path = vim.uri_encode(file, 'rfc3986'):gsub('%%2F', '/')
local url = ('http://127.0.0.1:%d/view%s%s'):format(port, windows and '/' or '', path)
local function page()
  return vim.system({ 'curl', '-s', '--max-time', '5', url }, { text = true }):wait().stdout or ''
end
local function shows(text)
  return vim.wait(8000, function() return page():find(text, 1, true) ~= nil end, 50)
end

require('mdv').setup({ port = port })
vim.cmd.edit(vim.fn.fnameescape(file))
vim.api.nvim_buf_set_lines(0, 0, -1, false, { '# Unsaved' })
vim.cmd('MdvPreview')
check('preview shows the unsaved buffer', shows('Unsaved'))
vim.api.nvim_buf_set_lines(0, 0, -1, false, { '# Typed later' })
check('edits arrive', shows('Typed later'))
vim.cmd('bwipeout!')
check('closing the buffer shows the file', shows('On disk'))
vim.cmd('MdvStop')
check('stops', vim.wait(8000, function() return page() == '' end, 50))
check('no messages', #notes == 0)
os.exit(0)

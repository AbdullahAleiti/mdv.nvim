if vim.g.loaded_mdv then return end
vim.g.loaded_mdv = true

vim.api.nvim_create_user_command('MdvPreview', function(o) require('mdv').preview({ invert = o.bang }) end,
  { bang = true, desc = 'Preview this file in the browser (! = the other tab mode)' })
vim.api.nvim_create_user_command('MdvJump', function() require('mdv').jump() end,
  { desc = 'Scroll the preview to the cursor line' })
vim.api.nvim_create_user_command('MdvStop', function() require('mdv').stop() end,
  { desc = 'Stop the preview server' })

-- Have the server running before the first preview is asked for.
vim.api.nvim_create_autocmd('FileType', {
  group = vim.api.nvim_create_augroup('mdv_autostart', {}),
  pattern = 'markdown',
  callback = function()
    vim.schedule(function()
      if require('mdv.config').options.autostart then require('mdv.client').start() end
    end)
  end,
})

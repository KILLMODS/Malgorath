-- Конфигурация Neovim LSP для Malgorath v3.0
vim.api.nvim_create_autocmd('FileType', {
  pattern = 'malgorath',
  callback = function()
    vim.lsp.start({
      name = 'malgorath-lsp',
      cmd = { 'malgorath-lsp' },
      root_dir = vim.fs.dirname(vim.fs.find({ 'Cargo.toml', '.git' }, { upward = true })[1]),
    })
  end,
})

command! MalgorathRun execute '!malgo-raf ' . shellescape(expand('%:p'))
command! MalgorathCheck execute '!malgo-raf ' . shellescape(expand('%:p')) . ' --check'
command! MalgorathCost execute '!malgo-raf ' . shellescape(expand('%:p')) . ' --cost-report'
command! MalgorathBuildExe execute '!malgo-raf ' . shellescape(expand('%:p')) . ' --emit=exe'

pub mod ast;
pub mod bytecode;
pub mod cli;
pub mod codegen;
pub mod collections;
pub mod cranelift_backend;
pub mod dap;
pub mod docgen;
pub mod ffi;
pub mod fmt;
pub mod layout;
pub mod lexer;
pub mod lsp;
pub mod migrate;
pub mod modules;
pub mod parser;
pub mod profiler;
pub mod repl;
pub mod test_runner;
pub mod typecheck;
pub mod unsafe_mem;
pub mod vm;

pub use malgorath_bignum as bignum_lib;
pub use malgorath_console as console_lib;
pub use malgorath_crypto as crypto_lib;
pub use malgorath_db as db_lib;
pub use malgorath_diff as diff_lib;
pub use malgorath_disasm as disasm_lib;
pub use malgorath_files as files_lib;
pub use malgorath_format as format_lib;
pub use malgorath_gui as gui_lib;
pub use malgorath_image as image_lib;
pub use malgorath_log as log_lib;
pub use malgorath_os as os_lib;
pub use malgorath_process as process_lib;
pub use malgorath_stdlib::{
    algebra, calculus, complex_math, compress_mod, data_mod, error, geometry, hash_mod, net_mod,
    random_mod, system_core, thread_mod, value,
};
pub use malgorath_text as text_lib;
pub use malgorath_time as time_lib;
pub use malgorath_win as win_lib;
pub use malgorath_win32 as win32_lib;
pub use malgorath_win64 as win64_lib;

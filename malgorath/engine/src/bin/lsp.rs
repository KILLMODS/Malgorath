fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--version" || a == "-v" || a == "-V") {
        println!(
            "Языковой сервер Malgorath LSP v{}",
            env!("CARGO_PKG_VERSION")
        );
        return;
    }
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!(
            "malgorath-lsp v{} - сервер Language Server Protocol (stdio)",
            env!("CARGO_PKG_VERSION")
        );
        return;
    }
    malgorath::lsp::run_lsp_server();
}

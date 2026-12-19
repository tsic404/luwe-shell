fn main() {
    if let Err(error) = luwe_shell::run() {
        eprintln!("luwe-shell: {error}");
        std::process::exit(1);
    }
}

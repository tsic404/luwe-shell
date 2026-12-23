fn main() {
    if let Err(error) = luwe_shell::run() {
        eprintln!("luwe-shell: {error}");
        let code = if error.starts_with(luwe_shell::TRUSTED_RECOVERY_PREFIX) {
            luwe_shell::TRUSTED_RECOVERY_EXIT_CODE
        } else {
            1
        };
        std::process::exit(code);
    }
}

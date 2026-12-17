fn main() {
    #[cfg(target_os = "linux")]
    std::process::exit(freefall_linux::cli::main());
    #[cfg(not(target_os = "linux"))]
    std::process::exit(freefall_client_core::runner::main(freefall_linux::CLIENT_NAME, freefall_linux::real_backends));
}

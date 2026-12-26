use std::process::exit;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match agent_surface::cli::run(&args) {
        Some(code) => exit(code),
        None => agent_surface::app::run(),
    }
}

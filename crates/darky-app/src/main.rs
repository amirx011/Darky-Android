fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(code) = darky_app::run_cli(&args) {
        std::process::exit(code);
    }
    darky_app::run_desktop();
}

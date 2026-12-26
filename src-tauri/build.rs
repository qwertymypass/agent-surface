fn main() {
    // generate_context! требует каталог фронтенда. На чистом клоне его ещё нет,
    // а cargo check и cargo test должны работать и без npm run build.
    std::fs::create_dir_all("../dist").expect("не удалось создать ../dist");
    tauri_build::build()
}

fn main() {
    // Without this, a new icon only shows up after a clean build.
    println!("cargo:rerun-if-changed=icons");
    tauri_build::build()
}

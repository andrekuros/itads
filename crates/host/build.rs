// The web UI is embedded from ../../ui/dist. Create a stub if it was not built
// yet so `cargo build` works on its own (run ./build.sh for the real UI).
fn main() {
    let dist = std::path::Path::new("../../ui/dist");
    if !dist.join("index.html").exists() {
        std::fs::create_dir_all(dist).unwrap();
        std::fs::write(dist.join("index.html"), "<!doctype html><title>ITA-DS</title><p>UI not built: run <code>./build.sh</code> and rebuild.</p>").unwrap();
    }
    println!("cargo:rerun-if-changed=../../ui/dist");
}

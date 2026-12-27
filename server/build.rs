fn main() {
    // Lets the server be built and tested alone, before the interface has been built.
    let _ = std::fs::create_dir_all("../web/dist");
    println!("cargo:rerun-if-changed=../web/dist");
}

use std::path::Path;

fn main() {
    let engine = Path::new("../../engine");

    cc::Build::new()
        .cpp(true)
        .std("c++17")
        .include(engine.join("include"))
        .file(engine.join("src/orderbook.cpp"))
        .file(engine.join("src/c_api.cpp"))
        .warnings(true)
        .compile("ironbook_engine");

    println!("cargo:rerun-if-changed=../../engine/include");
    println!("cargo:rerun-if-changed=../../engine/src");
}

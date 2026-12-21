fn main() {
    println!("cargo:rerun-if-changed=assets/logo-white.ico");
    println!("cargo:rerun-if-changed=build.rs");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/logo-white.ico");
        res.set("ProductName", "Halo");
        res.set("FileDescription", "Halo");
        res.compile().expect("failed to embed icon");
    }
}
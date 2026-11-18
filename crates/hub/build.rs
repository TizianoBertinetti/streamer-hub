fn main() {
    // espeak-ng lee el registro de Windows y su crate no enlaza esta biblioteca
    if std::env::var("CARGO_CFG_WINDOWS").is_ok() {
        println!("cargo:rustc-link-lib=advapi32");
    }
}

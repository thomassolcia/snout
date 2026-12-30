//! Embute o manifesto na janela. É ele que pede os controles com o visual atual do Windows e a nitidez certa em cada monitor.

fn main() {
    println!("cargo::rerun-if-changed=achei.manifest");
    if std::env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|env| env == "msvc") {
        let folder = std::env::var("CARGO_MANIFEST_DIR").unwrap();
        println!("cargo::rustc-link-arg-bin=achei=/MANIFEST:EMBED");
        println!("cargo::rustc-link-arg-bin=achei=/MANIFESTINPUT:{folder}\\achei.manifest");
    }
}

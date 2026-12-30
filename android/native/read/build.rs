/// The desktop's files ask for `phone` where Android keeps something its own way (a sealed key).
fn main() {
    println!("cargo::rustc-cfg=phone");
    println!("cargo::rustc-check-cfg=cfg(phone)");
    println!("cargo::rerun-if-changed=build.rs");
}

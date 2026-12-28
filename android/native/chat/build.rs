/// Some of the desktop's files draw as well as think; `phone` leaves the drawing out.
fn main() {
    println!("cargo::rustc-cfg=phone");
    println!("cargo::rustc-check-cfg=cfg(phone)");
    println!("cargo::rerun-if-changed=build.rs");
}

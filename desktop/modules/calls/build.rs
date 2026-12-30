fn main() {
    // WebRTC's Objective-C categories stay out of a library that isn't linked with this,
    // and the first call would end the program
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|s| s == "macos") {
        println!("cargo:rustc-link-arg=-ObjC");
    }
    let config = slint_build::CompilerConfiguration::new().with_style("fluent".into());
    slint_build::compile_with_config("ui/main.slint", config).expect("the interface didn't compile");
}

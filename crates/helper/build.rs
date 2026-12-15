/// The reader (`effodio-helper reader`) is a new process for every file and uses neither the model nor the windows of
/// Windows. Those libraries are loaded when something first asks for them, not at the start of each process.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        return;
    }
    for library in
        ["llama", "mtmd", "ggml", "ggml-base", "shell32", "crypt32", "ws2_32", "ole32", "oleaut32", "userenv"]
    {
        println!("cargo:rustc-link-arg-bins=/DELAYLOAD:{library}.dll");
    }
    println!("cargo:rustc-link-arg-bins=delayimp.lib");
}

fn main() {
    // unrar 0.5.8 can miss the advapi32 link under MSVC (RegOpenKeyExW).
    let target = std::env::var("TARGET").unwrap_or_default();
    if target.contains("windows") && target.contains("msvc") {
        println!("cargo:rustc-link-lib=advapi32");
    }
}

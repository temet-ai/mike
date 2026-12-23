pub fn main() {
    println!("cargo::rerun-if-changed=../test_executable.rs");
    println!("cargo::rerun-if-env-changed=CI");
    let in_ci = std::env::var_os("CI").is_some();
    let on_linux = std::env::var_os("CARGO_CFG_TARGET_OS").is_some_and(|os| os == "linux");
    if in_ci && on_linux {
        println!("cargo::rustc-link-arg=-no-pie");
    }
}

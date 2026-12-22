pub fn main() {
    println!("cargo::rerun-if-changed=../test_executable.rs");
    if std::env::var_os("CARGO_CFG_TARGET_OS").is_some_and(|os| os == "linux") {
        println!("cargo::rustc-link-arg=-no-pie");
    }
}

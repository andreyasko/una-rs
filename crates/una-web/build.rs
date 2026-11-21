//! With `embed`, a new build of web/dist rebuilds this crate: on stable Rust
//! `include_dir!` doesn't tell cargo which files it read.

fn main() {
    if std::env::var_os("CARGO_FEATURE_EMBED").is_some() {
        println!("cargo:rerun-if-changed=../../web/dist");
    }
    println!("cargo:rerun-if-changed=build.rs");
}

// `sqlx::migrate!` embeds the files that exist when it expands and, on
// stable Rust, watches only those: without this a new migration file is
// left out of the binary until some source file changes.
fn main() {
    println!("cargo:rerun-if-changed=migrations");
}

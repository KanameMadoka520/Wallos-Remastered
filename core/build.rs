// include_dir! embeds these at compile time. Tell Cargo about directory
// additions as well as edited files when rebuilding in the same workspace.
fn main() {
    println!("cargo::rerun-if-changed=views");
    println!("cargo::rerun-if-changed=i18n");
}

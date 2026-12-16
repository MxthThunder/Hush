// Embeds the app icon and version info into hush.exe.
fn main() {
    println!("cargo:rerun-if-changed=hush.rc");
    println!("cargo:rerun-if-changed=assets/hush.ico");
    embed_resource::compile("hush.rc", embed_resource::NONE).manifest_optional().unwrap();
}

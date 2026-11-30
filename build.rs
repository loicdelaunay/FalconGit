fn main() {
    println!("cargo:rerun-if-changed=assets/falcongit.rc");
    println!("cargo:rerun-if-changed=assets/falcongit.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile("assets/falcongit.rc", embed_resource::NONE)
            .manifest_optional()
            .expect("failed to embed Windows resources");
    }
}

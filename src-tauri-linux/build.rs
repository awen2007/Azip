fn main() {
    #[cfg(target_os = "macos")]
    {
        println!("cargo:rerun-if-changed=../macos/FileAssociations.m");
        cc::Build::new()
            .file("../macos/FileAssociations.m")
            .flag("-fobjc-arc")
            .flag("-mmacosx-version-min=11.0")
            .flag("-Wno-unguarded-availability-new")
            .compile("azip_file_associations");
        println!("cargo:rustc-link-lib=framework=Cocoa");
        println!("cargo:rustc-link-lib=framework=UniformTypeIdentifiers");
    }
    tauri_build::build()
}

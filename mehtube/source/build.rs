fn main() {
    let ff = std::env::var("FF32").unwrap_or("ffmpeg32".into());
    cc::Build::new()
        .file("src/player.c")
        .include(format!("{ff}/include"))
        .flag("-march=pentium-m")
        .flag("-mfpmath=sse")
        .pic(false)
        .opt_level(3)
        .flag("-fno-asynchronous-unwind-tables")
        .warnings(false)
        .compile("player");
    println!("cargo:rustc-link-search=native={ff}/lib");
    for l in ["avformat", "avcodec", "avutil"] {
        println!("cargo:rustc-link-lib=static={l}");
    }
    println!("cargo:rustc-link-lib=m");
    println!("cargo:rustc-link-arg=-Wl,--gc-sections");
    println!("cargo:rerun-if-changed=src/player.c");
}

use std::{env, path::Path, process::Command};

fn run(c: &mut Command) {
    let s = c.status().expect("gcc or windres not found, MinGW is required");
    assert!(s.success(), "could not compile the resource file");
}

fn main() {
    println!("cargo:rerun-if-changed=assets");
    let source = Path::new(&env::var("CARGO_MANIFEST_DIR").unwrap()).join("assets");
    let output = env::var("OUT_DIR").unwrap();
    let output = Path::new(&output);
    let folder = source.join("icons");
    let mut icons: Vec<String> = std::fs::read_dir(&folder)
        .expect("assets/icons is missing")
        .flatten()
        .map(|f| f.path())
        .filter(|p| p.extension().is_some_and(|e| e == "png"))
        .map(|p| format!("({:?}, include_bytes!({:?})),", p.file_stem().unwrap().to_str().unwrap(), p))
        .collect();
    icons.sort();
    let table = format!("pub static ICONS: [(&str, &[u8]); {}] = [{}];", icons.len(), icons.concat());
    std::fs::write(output.join("icons.rs"), table).unwrap();

    run(Command::new("windres")
        .current_dir(&source)
        .args(["rustdebloat.rc", "-O", "coff", "-o"])
        .arg(output.join("resource.o")));

    std::fs::write(output.join("empty.c"), "").unwrap();
    run(Command::new("gcc").arg("-c").arg(output.join("empty.c")).arg("-o").arg(output.join("default-manifest.o")));
    println!("cargo:rustc-link-arg-bins=-Wl,-u,_load_config_used");
    println!("cargo:rustc-link-arg-bins=-B{}", output.display());
    println!("cargo:rustc-link-arg-bins={}", output.join("resource.o").display());
}

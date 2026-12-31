use std::{collections::BTreeSet, env, ffi::c_void, fs, path::Path, process::Command};

#[link(name = "cabinet", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateCompressor(algorithm: u32, allocation: *const c_void, handle: *mut isize) -> i32;
    fn Compress(handle: isize, data: *const u8, size: usize, out: *mut u8, room: usize, used: *mut usize) -> i32;
}

fn pack(text: &str) -> Vec<u8> {
    let (mut handle, mut used, mut out) = (0, 0, vec![0; text.len() + 4096]);
    unsafe {
        assert!(CreateCompressor(5, std::ptr::null(), &mut handle) != 0, "no compressor");
        let done = Compress(handle, text.as_ptr(), text.len(), out.as_mut_ptr(), out.len(), &mut used);
        assert!(done != 0, "could not compress the texts");
    }
    out.truncate(used);
    out
}

fn texts(folder: &Path, output: &Path) {
    let mut files: Vec<_> = fs::read_dir(folder).expect("assets/lang is missing").flatten().map(|f| f.path()).collect();
    files.sort();
    let read = |p: &Path| fs::read_to_string(p).unwrap().replace('\r', "");
    let files: Vec<(String, String)> =
        files.iter().map(|p| (p.file_stem().unwrap().to_str().unwrap().into(), read(p))).collect();
    let rows = |t: &str| -> Vec<(String, String)> {
        t.lines().filter_map(|l| l.split_once('\t')).map(|(k, v)| (k.into(), v.into())).collect()
    };
    let keys: BTreeSet<String> = files.iter().flat_map(|f| rows(&f.1)).map(|r| r.0).collect();
    let write = |name: &str, text: &str| {
        fs::write(output.join(name), pack(text)).unwrap();
        format!("{}, include_bytes!({:?})", text.len(), output.join(name))
    };
    let joined = |l: Vec<&str>| l.join("\n");
    let mut code = format!(
        "pub static KEYS: (usize, &[u8]) = ({});",
        write("keys.bin", &joined(keys.iter().map(|k| k.as_str()).collect()))
    );
    code += &format!("pub static TEXTS: [(&str, usize, &[u8]); {}] = [", files.len());
    for (name, text) in &files {
        let known: std::collections::HashMap<String, String> = rows(text).into_iter().collect();
        let values = keys.iter().map(|k| known.get(k).map_or("", |v| v.as_str())).collect();
        code += &format!("({name:?}, {}),", write(&format!("{name}.bin"), &joined(values)));
    }
    fs::write(output.join("texts.rs"), code + "];").unwrap();
}

fn run(c: &mut Command) {
    let s = c.status().expect("gcc or windres not found, MinGW is required");
    assert!(s.success(), "could not compile the resource file");
}

fn main() {
    println!("cargo:rerun-if-changed=assets");
    let source = Path::new(&env::var("CARGO_MANIFEST_DIR").unwrap()).join("assets");
    let output = env::var("OUT_DIR").unwrap();
    let output = Path::new(&output);
    texts(&source.join("lang"), output);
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

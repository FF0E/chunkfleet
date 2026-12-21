// Puts what the core ships inside it into OUT_DIR: the panel's pages from web/build/client, and the
// agents and the bridge from dist/embed (scripts/build.sh fills it). Anything missing becomes an
// empty placeholder, so a plain `cargo build` works; such a core says what it lacks.
use std::path::Path;

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let dest = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &dest);
        } else {
            std::fs::copy(entry.path(), dest).unwrap();
        }
    }
}

fn main() {
    let root = Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("../..");
    let out = Path::new(&std::env::var("OUT_DIR").unwrap()).to_path_buf();
    let web = root.join("web/build/client");
    println!("cargo:rerun-if-changed={}", web.display());
    let _ = std::fs::remove_dir_all(out.join("web"));
    if web.join("index.html").is_file() {
        copy_dir(&web, &out.join("web"));
    } else {
        std::fs::create_dir_all(out.join("web")).unwrap();
        std::fs::write(
            out.join("web/index.html"),
            "<!doctype html><title>Panel not built</title><p>This core was built without the panel's pages. Build them with scripts/build.sh.</p>",
        )
        .unwrap();
    }
    for name in ["agent-x86_64", "agent-aarch64", "bridge.jar"] {
        let src = root.join("dist/embed").join(name);
        println!("cargo:rerun-if-changed={}", src.display());
        if src.is_file() {
            std::fs::copy(&src, out.join(name)).unwrap();
        } else {
            std::fs::write(out.join(name), b"").unwrap();
        }
    }
}

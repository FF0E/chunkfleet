// Reads the project's name from the file NAME at the repository root, so it lives in one place, and
// the build's name from the variable BUILD, which the workflow sets.
fn main() {
    let dir = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    let path = std::path::Path::new(&dir).join("../../NAME");
    println!("cargo:rerun-if-changed={}", path.display());
    let name = std::fs::read_to_string(&path).expect("the file NAME at the repository root");
    let name = name.trim();
    assert!(
        !name.is_empty()
            && name
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'),
        "NAME must hold lowercase letters, digits and hyphens only"
    );
    println!("cargo:rustc-env=PROJECT_NAME={name}");
    println!("cargo:rerun-if-env-changed=BUILD");
    let build = std::env::var("BUILD")
        .ok()
        .filter(|b| !b.is_empty())
        .unwrap_or_else(|| "local".into());
    println!("cargo:rustc-env=PROJECT_BUILD={build}");
}

//! Embeds the built UI and records which checkout the plugin came from.

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

fn main() {
    let root = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("../..");
    let root = plain(&root.canonicalize().unwrap());

    println!("cargo:rustc-env=TERN_WORKTREE={}", root.display());
    println!(
        "cargo:rustc-env=TERN_BRANCH={}",
        git(&root, &["rev-parse", "--abbrev-ref", "HEAD"])
    );
    println!(
        "cargo:rustc-env=TERN_COMMIT={}",
        git(&root, &["rev-parse", "--short", "HEAD"])
    );
    // In a worktree `.git` is a file, so ask git where these really are.
    for name in ["HEAD", "logs/HEAD"] {
        let path = git(&root, &["rev-parse", "--git-path", name]);
        if root.join(&path).exists() {
            println!("cargo:rerun-if-changed={}", root.join(path).display());
        }
    }

    println!("cargo:rerun-if-env-changed=TERN_VITE_PORT");
    let port = env::var("TERN_VITE_PORT").unwrap_or_else(|_| "5173".into());
    println!("cargo:rustc-env=TERN_VITE_PORT={port}");

    let dist = root.join("ui").join("dist");
    println!("cargo:rerun-if-changed={}", dist.display());
    let mut files = Vec::new();
    collect(&dist, &mut files);
    files.sort();
    let mut code = String::from("pub static ASSETS: &[(&str, &[u8])] = &[\n");
    for file in files {
        println!("cargo:rerun-if-changed={}", file.display());
        let name = file.strip_prefix(&dist).unwrap().to_string_lossy();
        let name = name.replace('\\', "/");
        code += &format!("    ({name:?}, include_bytes!({:?})),\n", file.display());
    }
    code += "];\n";
    let out = Path::new(&env::var("OUT_DIR").unwrap()).join("assets.rs");
    fs::write(out, code).unwrap();
}

/// Removes the `\\?\` prefix that `canonicalize` adds on Windows.
fn plain(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(&text))
}

fn git(root: &Path, args: &[&str]) -> String {
    let output = Command::new("git").args(args).current_dir(root).output();
    match output {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).trim().to_owned(),
        _ => "unknown".into(),
    }
}

fn collect(dir: &Path, files: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect(&path, files);
        } else {
            files.push(path);
        }
    }
}

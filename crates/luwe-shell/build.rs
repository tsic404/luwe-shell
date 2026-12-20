use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

fn sha256(data: &[u8]) -> [u8; 32] {
    let mut state: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = data.to_vec();
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in padded.as_chunks::<64>().0 {
        let mut schedule = [0u32; 64];
        for (index, word) in chunk.as_chunks::<4>().0.iter().enumerate() {
            schedule[index] = u32::from_be_bytes(*word);
        }
        for index in 16..64 {
            let s0 = schedule[index - 15].rotate_right(7)
                ^ schedule[index - 15].rotate_right(18)
                ^ (schedule[index - 15] >> 3);
            let s1 = schedule[index - 2].rotate_right(17)
                ^ schedule[index - 2].rotate_right(19)
                ^ (schedule[index - 2] >> 10);
            schedule[index] = schedule[index - 16]
                .wrapping_add(s0)
                .wrapping_add(schedule[index - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = state;
        for index in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(SHA256_K[index])
                .wrapping_add(schedule[index]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        state[0] = state[0].wrapping_add(a);
        state[1] = state[1].wrapping_add(b);
        state[2] = state[2].wrapping_add(c);
        state[3] = state[3].wrapping_add(d);
        state[4] = state[4].wrapping_add(e);
        state[5] = state[5].wrapping_add(f);
        state[6] = state[6].wrapping_add(g);
        state[7] = state[7].wrapping_add(h);
    }
    let mut digest = [0u8; 32];
    for (index, word) in state.iter().enumerate() {
        digest[index * 4..index * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    digest
}

fn is_full_sha(value: &str) -> bool {
    value.len() == 40 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn git(root: &Path, args: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .current_dir(root)
        .args(args)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn resolve_git_dir(root: &Path) -> Option<PathBuf> {
    if let Some(git_dir) = git(root, &["rev-parse", "--absolute-git-dir"]) {
        let path = PathBuf::from(git_dir.trim());
        if path.is_dir() {
            return Some(path);
        }
    }
    let dot_git = root.join(".git");
    if dot_git.is_dir() {
        return Some(dot_git);
    }
    if dot_git.is_file() {
        if let Ok(text) = fs::read_to_string(&dot_git) {
            if let Some(rest) = text.strip_prefix("gitdir:") {
                let path = PathBuf::from(rest.trim());
                let path = if path.is_absolute() {
                    path
                } else {
                    root.join(path)
                };
                if path.is_dir() {
                    return Some(path);
                }
            }
        }
    }
    None
}

fn head_from_git_dir(root: &Path) -> Option<String> {
    let git_dir = resolve_git_dir(root)?;
    let head = fs::read_to_string(git_dir.join("HEAD")).ok()?;
    let head = head.trim();
    if is_full_sha(head) {
        return Some(head.to_ascii_lowercase());
    }
    let reference = head.strip_prefix("ref: ")?.trim();
    if let Ok(value) = fs::read_to_string(git_dir.join(reference)) {
        let value = value.trim();
        if is_full_sha(value) {
            return Some(value.to_ascii_lowercase());
        }
    }
    let packed = fs::read_to_string(git_dir.join("packed-refs")).ok()?;
    for line in packed.lines() {
        let line = line.trim();
        if line.starts_with('#') || line.starts_with('^') {
            continue;
        }
        let mut parts = line.split_whitespace();
        if let (Some(sha), Some(name)) = (parts.next(), parts.next()) {
            if name == reference && is_full_sha(sha) {
                return Some(sha.to_ascii_lowercase());
            }
        }
    }
    None
}

fn source_inputs(root: &Path) -> Vec<(String, PathBuf)> {
    let mut files = Vec::new();
    fn walk(base: &Path, dir: &Path, out: &mut Vec<(String, PathBuf)>) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(base, &path, out);
            } else if path.is_file() {
                if let Ok(relative) = path.strip_prefix(base) {
                    out.push((relative.to_string_lossy().replace('\\', "/"), path));
                }
            }
        }
    }
    for relative in [
        "Cargo.toml",
        "Cargo.lock",
        "crates/luwe-shell/Cargo.toml",
        "crates/luwe-shell/build.rs",
        "crates/luwe-shell-core/Cargo.toml",
    ] {
        let path = root.join(relative);
        if path.is_file() {
            files.push((relative.to_string(), path));
        }
    }
    for directory in ["crates/luwe-shell/src", "crates/luwe-shell-core/src"] {
        let path = root.join(directory);
        if path.is_dir() {
            walk(root, &path, &mut files);
        }
    }
    files.sort_by(|left, right| left.0.cmp(&right.0));
    files
}

fn source_digest(root: &Path) -> (String, Vec<String>) {
    let files = source_inputs(root);
    let mut stream = Vec::new();
    let mut watched = Vec::new();
    for (relative, path) in &files {
        watched.push(path.display().to_string());
        stream.extend_from_slice(relative.as_bytes());
        stream.push(b'\n');
        if let Ok(bytes) = fs::read(path) {
            stream.extend_from_slice(&bytes);
        }
        stream.push(0);
    }
    let digest = sha256(&stream);
    let hex = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    (hex, watched)
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src");
    println!("cargo:rerun-if-changed=Cargo.toml");
    println!("cargo:rerun-if-changed=../luwe-shell-core/src");
    println!("cargo:rerun-if-changed=../luwe-shell-core/Cargo.toml");
    println!("cargo:rerun-if-changed=../../Cargo.toml");
    println!("cargo:rerun-if-changed=../../Cargo.lock");

    let root = std::env::var("CARGO_MANIFEST_DIR")
        .ok()
        .map(PathBuf::from)
        .map(|manifest| manifest.join("../.."))
        .and_then(|root| root.canonicalize().ok());
    let Some(root) = root else {
        println!("cargo:rustc-env=LUWE_SHELL_BUILD_SHA=unknown");
        println!("cargo:rustc-env=LUWE_SHELL_SOURCE_DIGEST=unknown");
        return;
    };

    let (digest, digest_inputs) = source_digest(&root);
    println!("cargo:rustc-env=LUWE_SHELL_SOURCE_DIGEST={digest}");
    for input in digest_inputs {
        println!("cargo:rerun-if-changed={input}");
    }

    if let Some(git_dir) = resolve_git_dir(&root) {
        let head_path = git_dir.join("HEAD");
        println!("cargo:rerun-if-changed={}", head_path.display());
        if let Ok(head) = fs::read_to_string(&head_path) {
            if let Some(reference) = head.strip_prefix("ref: ") {
                println!(
                    "cargo:rerun-if-changed={}",
                    git_dir.join(reference.trim()).display()
                );
            }
        }
        let packed_refs = git_dir.join("packed-refs");
        if packed_refs.is_file() {
            println!("cargo:rerun-if-changed={}", packed_refs.display());
        }
    }

    let mut build_sha = git(&root, &["rev-parse", "HEAD"])
        .map(|value| value.trim().to_string())
        .filter(|value| is_full_sha(value))
        .or_else(|| head_from_git_dir(&root))
        .unwrap_or_else(|| "unknown".into());
    if build_sha != "unknown" {
        let dirty = git(&root, &["status", "--porcelain"]).unwrap_or_default();
        if !dirty.trim().is_empty() {
            build_sha.push_str("-dirty");
        }
    }
    println!("cargo:rustc-env=LUWE_SHELL_BUILD_SHA={build_sha}");
}

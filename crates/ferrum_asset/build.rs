//! Gives the code of this crate a number. Content that was made by other code
//! must not be reused; see derived.rs.

use std::{
    fs,
    hash::{DefaultHasher, Hash, Hasher},
};

fn main() {
    println!("cargo::rerun-if-changed=src");
    println!("cargo::rerun-if-changed=build.rs");
    let entries = fs::read_dir("src").into_iter().flatten().flatten();
    let mut files: Vec<_> = entries.map(|entry| entry.path()).collect();
    files.sort();
    let mut number = DefaultHasher::new();
    for file in files {
        fs::read(file).unwrap_or_default().hash(&mut number);
    }
    println!("cargo::rustc-env=FERRUM_ASSET_CODE={:x}", number.finish());
}

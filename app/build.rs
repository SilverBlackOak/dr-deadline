//! Uses the supplied art in ..\art\dr-deadline if it is there, else the plain grey placeholder.
use std::{env, fs, path::Path};
fn main() {
    let art = Path::new("../art/dr-deadline");
    let files = ["deadline-sheet.png", "deadline-sheet.json", "phrases.json"];
    println!("cargo:rerun-if-changed=../art/dr-deadline");
    println!("cargo:rerun-if-changed=placeholder");
    println!("cargo:rerun-if-changed=ui/index.html");
    let real = files.iter().all(|f| art.join(f).exists());
    let from = if real { art } else { println!("cargo:warning=using the placeholder art"); Path::new("placeholder") };
    let out = env::var("OUT_DIR").unwrap();
    for f in files { fs::copy(from.join(f), Path::new(&out).join(f)).unwrap(); }
    fs::copy(from.join(files[0]), "ui/sheet.png").unwrap();
    tauri_build::build()
}
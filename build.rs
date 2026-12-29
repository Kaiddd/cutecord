//! Builds the part that runs in Discord (`src/inside.rs`) and lays it out as it will be in memory.
use std::{env, fs, path::PathBuf, process::Command};

// Follow the worktree's HEAD as well as its branch, including commits that change only documentation.
fn revision() {
    let git = |args: &[&str]| {
        let output = Command::new("git").args(args).output().ok()?;
        output.status.success().then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
    };
    for name in [Some("HEAD".into()), git(&["symbolic-ref", "-q", "HEAD"]), Some("packed-refs".into())].into_iter().flatten() {
        if let Some(path) = git(&["rev-parse", "--git-path", &name]).filter(|p| PathBuf::from(p).is_file()) {
            println!("cargo:rerun-if-changed={path}")
        }
    }
    if let Some(id) = git(&["rev-parse", "--verify", "HEAD"]).filter(|id| id.len() == 40 && id.bytes().all(|b| b.is_ascii_hexdigit())) {
        println!("cargo:rustc-env=CUTECORD_REVISION={id}")
    }
}

fn main() {
    revision();
    for f in ["build.rs", "inside/lib.rs", "src/inside.rs"] {
        println!("cargo:rerun-if-changed={f}")
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let dll = out.join("inside.dll");
    let ok = Command::new(env::var_os("RUSTC").unwrap())
        .args([
            "inside/lib.rs",
            "--crate-name",
            "inside",
            "--crate-type",
            "cdylib",
            "--edition",
            "2021",
            "--target",
            "x86_64-pc-windows-msvc",
            "-Copt-level=2",
            "-Cpanic=abort",
            "-Cdebuginfo=0",
            "-Ccodegen-units=1",
            "-Clink-arg=/NOENTRY",
            "-Clink-arg=/NODEFAULTLIB",
            "-Clink-arg=/DEBUG:NONE",
            "-Adead_code",
            "-o",
        ])
        .arg(&dll)
        .status()
        .expect("rustc")
        .success();
    assert!(ok, "building inside/lib.rs failed");

    let d = fs::read(&dll).unwrap();
    let n = |o: usize, l: usize| d[o..o + l].iter().rev().fold(0usize, |a, b| a << 8 | *b as usize);
    let pe = n(0x3c, 4);
    let (sections, opt) = (n(pe + 6, 2), pe + 24);
    let (base, size) = (n(opt + 24, 8), n(opt + 56, 4));
    let mut image = vec![0u8; size];
    for i in 0..sections {
        let s = opt + n(pe + 20, 2) + i * 40;
        let (len, at, raw_len, raw) = (n(s + 8, 4), n(s + 12, 4), n(s + 16, 4), n(s + 20, 4));
        image[at..at + len.min(raw_len)].copy_from_slice(&d[raw..raw + len.min(raw_len)]);
    }
    let dir = |i: usize| (n(opt + 112 + i * 8, 4), n(opt + 116 + i * 8, 4));
    let m = |o: usize, l: usize| image[o..o + l].iter().rev().fold(0usize, |a, b| a << 8 | *b as usize);
    assert_eq!(dir(1).1, 0, "the inside part needs imports");
    // The addresses in it.
    let (mut at, end) = (dir(5).0, dir(5).0 + dir(5).1);
    let mut addresses = vec![];
    while at < end {
        let (page, len) = (m(at, 4), m(at + 4, 4));
        for e in (at + 8..at + len).step_by(2) {
            let v = m(e, 2);
            match v >> 12 {
                0 => {}
                10 => {
                    let o = page + (v & 0xfff);
                    addresses.push((o, m(o, 8) - base))
                }
                t => panic!("relocation of type {t}"),
            }
        }
        at += len;
    }
    let ex = dir(0).0;
    let export = |name: &str| {
        (0..m(ex + 24, 4))
            .find_map(|i| {
                let s = m(m(ex + 32, 4) + i * 4, 4);
                (&image[s..s + name.len() + 1] == format!("{name}\0").as_bytes()).then(|| m(m(ex + 28, 4) + m(m(ex + 36, 4) + i * 2, 2) * 4, 4))
            })
            .unwrap_or_else(|| panic!("no {name}"))
    };
    let hooks = export("CC_HOOKS");
    let hooks: Vec<usize> = (0..4).map(|i| m(hooks + i * 8, 8) - base).collect();
    let text = format!("pub const ADDRESSES: &[(usize, usize)] = &{addresses:?};\npub const CONFIG: usize = {};\npub const HOOKS: [usize; 4] = {hooks:?};\npub const UNWIND: (usize, usize) = ({}, {});\n", export("CC_CONFIG"), dir(3).0, dir(3).1 / 12);
    fs::write(out.join("inside.bin"), &image).unwrap();
    fs::write(out.join("inside_image.rs"), text).unwrap();
}

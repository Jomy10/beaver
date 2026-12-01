use std::fmt::Write;
use std::path::Path;
use std::process::{Command, Stdio};

#[test]
fn test() {
    let dir = tempdir::TempDir::new("bvr-test-custom").unwrap();
    let cwd = std::path::absolute(std::env::current_dir().unwrap()).unwrap();
    let exe = cwd.join(env!("CARGO_BIN_EXE_beaver"));
    let pwd = cwd.join("../examples/custom-target");
    let bvr_file = pwd.join("beaver.rb");

    let status = Command::new(&exe)
        .current_dir(dir.path())
        .args([
            "--run",
            "-f", bvr_file.to_str().unwrap(),
        ])
        .status()
        .unwrap();

    assert!(status.success());

    let path_out = Command::new(&exe)
        .current_dir(dir.path())
        .args([
            "--artifact",
            "-f", bvr_file.to_str().unwrap(),
            "MyProject:Test", "exe"
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .output()
        .unwrap();

    assert!(path_out.status.success());

    let path = String::from_utf8(path_out.stdout).unwrap();
    let tmpdir = std::fs::canonicalize(dir.path()).unwrap();
    assert!(Path::new(&path).strip_prefix(&tmpdir).is_ok(), "Path {} is not inside of {}", path, tmpdir.display());

    println!("{}", tree(tmpdir));
    println!("exe path: {}", path);

    let path = Path::new(path.trim_end());
    assert!(path.exists());

    let out = Command::new(path)
        .current_dir(dir.path())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .output()
        .unwrap();

    assert!(out.status.success());

    let out = String::from_utf8(out.stdout).unwrap();
    assert_eq!(out, "Hello!\n");
}

fn tree(dir: impl AsRef<Path>) -> String {
    let dir = dir.as_ref();
    let mut buffer = String::new();
    buffer.write_str(&dir.to_string_lossy()).unwrap();
    buffer.write_str("\n").unwrap();
    tree_impl(dir, 0, &mut buffer);
    return buffer;
}

const INDENT_STR: &'static str = "│  ";

fn tree_impl(dir: &Path, indent: u32, buffer: &mut String) {
    let entries = std::fs::read_dir(dir).unwrap();
    let mut entries = entries.into_iter().peekable();

    while let Some(entry) = entries.next() {
        let entry = entry.unwrap();
        let ft = entry.file_type().unwrap();
        let branch = if entries.peek().is_some() || ft.is_dir() { "├─ " } else { "└─ " };
        for _ in 0..indent {
            buffer.write_str(INDENT_STR).unwrap();
        }
        buffer.write_str(branch).unwrap();
        buffer.write_str(&entry.file_name().to_string_lossy()).unwrap();
        if ft.is_dir() {
            buffer.write_str("\n").unwrap();
            tree_impl(&entry.path(), indent + 1, buffer);
        } else if ft.is_file() {
            buffer.write_str("\n").unwrap();
        } else if ft.is_symlink() {
            buffer.write_str(" -> ...\n").unwrap();
        } else {
            buffer.write_str(" (?)\n").unwrap();
        }
    }
}

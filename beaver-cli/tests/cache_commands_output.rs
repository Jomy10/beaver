use std::fs;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::process::{Command, Stdio};

#[test]
fn test() {
    let dir = tempdir::TempDir::new("bvr-test-custom").unwrap();
    let cwd = std::path::absolute(std::env::current_dir().unwrap()).unwrap();
    let exe = cwd.join(env!("CARGO_BIN_EXE_beaver"));
    let pwd = cwd.join("../examples/cache-commands");
    let bvr_file = pwd.join("beaver.rb");

    let out = Command::new(&exe)
        .current_dir(dir.path())
        .args([
            "-f", bvr_file.to_str().unwrap(),
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .output()
        .unwrap();

    assert!(out.status.success());
    let out = String::from_utf8(out.stdout).unwrap();
    assert!(out.starts_with("input.txt changed"), "got: {}", out);

    let out = Command::new(&exe)
        .current_dir(dir.path())
        .args([
            "-f", bvr_file.to_str().unwrap(),
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .output()
        .unwrap();

    assert!(out.status.success());
    let out = String::from_utf8(out.stdout).unwrap();
    assert!(!out.starts_with("input.txt changed"), "got: {}", out);

    let input_txt = pwd.join("input.txt");
    let current = fs::read_to_string(&input_txt).unwrap();

    ensure(|| {
        fs::write(&input_txt, "NEW CONTENT!").unwrap();

        let out = Command::new(&exe)
            .current_dir(dir.path())
            .args([
                "-f", bvr_file.to_str().unwrap(),
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .output()
            .unwrap();

        assert!(out.status.success());
        assert!(String::from_utf8(out.stdout).unwrap().starts_with("input.txt changed"));
    }, || {
        fs::write(&input_txt, current).unwrap();
    })
}

fn ensure<F, T>(f: F, ensure: impl FnOnce()) -> T
    where F: FnOnce() -> T
{
    let t = catch_unwind::<AssertUnwindSafe<F>, T>(AssertUnwindSafe(f));
    ensure();
    return t.unwrap();
}

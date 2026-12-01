use std::error::Error;
use std::fmt::Write;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use beaver::{Beaver, OptimizationMode};
use beaver_frontend::execute_beaver_script;
use beaver_ruby::BeaverRubyContext;
use camino::{Utf8Path, Utf8PathBuf};
use target_lexicon::Triple;
use tempdir::TempDir;

pub trait AssertIn<T: ?Sized> {
    fn isin(&self, other: &T) -> bool;
}

impl AssertIn<Path> for Utf8PathBuf {
    fn isin(&self, other: &Path) -> bool {
        self.strip_prefix(other).is_ok()
    }
}

impl AssertIn<PathBuf> for Utf8PathBuf {
    fn isin(&self, other: &PathBuf) -> bool {
        self.strip_prefix(other.as_path()).is_ok()
    }
}

impl AssertIn<PathBuf> for &Utf8Path {
    fn isin(&self, other: &PathBuf) -> bool {
        self.strip_prefix(other).is_ok()
    }
}

impl AssertIn<Path> for &Utf8Path {
    fn isin(&self, other: &Path) -> bool {
        self.strip_prefix(other).is_ok()
    }
}

#[macro_export]
macro_rules! expect_struct {
    // done
    (@parse $s:expr;) => {};
    // skip stray commas
    (@parse $s:expr; , $($rest:tt)*) => {
        $crate::expect_struct!(@parse $s; $($rest)*)
    };
    (@parse $s:expr; $($field:ident $(($($args:tt)*))?).+ => $value:expr, $($rest:tt)*) => {
        assert_eq!($s.$($field $(($($args)*))?).+, $value);
        $crate::expect_struct!(@parse $s; $($rest)*)
    };
    (@parse $s:expr; $($field:ident $(($($args:tt)*))?).+ in $value:expr, $($rest:tt)*) => {
        assert!($s.$($field $(($($args)*))?).+.isin($value));
        $crate::expect_struct!(@parse $s; $($rest)*)
    };

    // Entry point
    ($s:expr, $($rest:tt)*) => {
        $crate::expect_struct!(@parse $s; $($rest)* ,)
    };
}

#[macro_export]
macro_rules! expect_target {
    ($proj:expr, $target_name:expr, $($tokens:tt)*) => {
        {
            let target = $proj.get_target_by_name($target_name);
            let target = $crate::check_ok!(target);
            $crate::expect_struct!(target, $($tokens)*);
            target
        }
    };
}

#[macro_export]
macro_rules! check_ok {
    ($val:expr) => {
        {
            assert!($val.is_ok());
            $val.unwrap()
        }
    };
}

pub fn default_beaver(script: impl AsRef<Path>)
    -> Result<(
        Arc<Beaver>,
        Arc<BeaverRubyContext>,
        TempDir
    ), Box<dyn Error>>
{
    let temp_dir = tempdir::TempDir::new(&format!("beaver_test_{}", uuid::Uuid::new_v4()))?;
    let base_dir = temp_dir.path();

    let (bvr, rb) = execute_beaver_script(
        base_dir,
        None,
        None,
        Triple::host(),
        OptimizationMode::Debug,
        true, true,
        script.as_ref().canonicalize()?,
        [].into_iter()
    )?;

    Ok((bvr, rb, temp_dir))
}

pub fn default_beaver_with_args(script: impl AsRef<Path>, args: impl Iterator<Item = String>)
    -> Result<(
        Arc<Beaver>,
        Arc<BeaverRubyContext>,
        PathBuf
    ), Box<dyn Error>>
{
    let temp_dir = tempdir::TempDir::new(&format!("beaver_test_{}", uuid::Uuid::new_v4()))?;
    let base_dir = temp_dir.path();

    let (bvr, rb) = execute_beaver_script(
        base_dir,
        None,
        None,
        Triple::host(),
        OptimizationMode::Debug,
        true, true,
        script.as_ref().canonicalize()?,
        args
    )?;

    Ok((bvr, rb, base_dir.to_path_buf()))
}

pub fn tree(dir: impl AsRef<Path>) -> String {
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

pub fn init_log() {
    colog::basic_builder().is_test(true).filter_level(log::LevelFilter::Trace).init();
}

pub fn try_capture_stdout<E>(f: impl FnOnce() -> Result<(), E>) -> Result<String, E> {
    let mut buf = gag::BufferRedirect::stdout().unwrap();
    let res = f();
    let mut out = String::new();
    buf.read_to_string(&mut out).unwrap();
    if res.is_err() {
        println!("stdout: {}", out)
    }
    return res.map(|_| out);
}

pub fn capture_stdout(f: impl FnOnce()) -> String {
    let mut buf = gag::BufferRedirect::stdout().unwrap();
    f();
    let mut out = String::new();
    buf.read_to_string(&mut out).unwrap();
    return out;
}

pub fn capture_stdout_stderr(f: impl FnOnce()) -> (String, String) {
    let mut out = gag::BufferRedirect::stdout().unwrap();
    let mut err = gag::BufferRedirect::stderr().unwrap();
    f();
    let mut outs = String::new();
    let mut errs = String::new();
    out.read_to_string(&mut outs).unwrap();
    err.read_to_string(&mut errs).unwrap();
    return (outs, errs);
}

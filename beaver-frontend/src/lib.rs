#![feature(once_cell_try, formatting_options)]

moduse!(error);

use std::ffi::OsStr;
use std::fmt::{self, FormattingOptions};
use std::io::Write;
use std::path::Path;
use std::sync::{Arc, OnceLock};

use beaver::target::Target;
use beaver::target::params::ArtifactType;
use beaver_ruby::BeaverRubyContext;
use camino::{Utf8Path, Utf8PathBuf};
use target_lexicon::Triple;
use utils::moduse;
use utils::path::IntoUtf8PathBuf;
use utils::sync::OnceTake;

pub use beaver::{Beaver, BeaverError, OptimizationMode, PrintOptions};

pub enum FrontendCommand<'a> {
    Build {
        targets: Option<Box<dyn Iterator<Item = &'a str> + 'a>>
    },
    Run {
        target: Option<&'a str>,
        args: Option<Box<dyn Iterator<Item = &'a str> + 'a>>
    },
    List(PrintOptions),
    Artifact {
        target: &'a str,
        artifact: Option<&'a str>,
        display_artifact: bool,
    }
}

pub fn beaver(
    base_dir: impl IntoUtf8PathBuf,
    build_dir: Option<Utf8PathBuf>,
    color_enabled: Option<bool>,
    target_triple: Triple,
    opt: OptimizationMode,
    debug: bool,
    verbose: bool,

    script_file: impl AsRef<Path>,
    args: impl Iterator<Item = String>,

    subcommand: FrontendCommand<'_>,
) -> crate::Result<()> {
    let (bvr, rb) = execute_beaver_script(base_dir, build_dir, color_enabled, target_triple, opt, debug, verbose, script_file, args)?;

    bvr.finalize()?;

    match subcommand {
        FrontendCommand::Build { targets } => {
            if let Some(targets_iter) = targets {
                bvr.build(&targets_iter
                    .map(|target_name| bvr.get_target(target_name))
                    .collect::<std::result::Result<Vec<Arc<Target>>, BeaverError>>()?)?;
            } else {
                bvr.build(&bvr.get_current_project()?.targets()?)?;
            }
        },
        FrontendCommand::Run { target, args } => {
            let target = if let Some(target) = target {
                bvr.get_target(target)?
            } else {
                let proj = bvr.get_current_project()?;
                proj.default_executable()?
                    .ok_or_else(|| Error::NoDefaultExecutable(proj.name().clone()))?
            };

            if let Some(args) = args {
                bvr.run(target, args)?;
            } else {
                bvr.run(target, (&[] as &[&OsStr]).into_iter())?;
            }
        },
        FrontendCommand::List(opts) => {
            let mut stdout = StdoutWriter(std::io::stdout().lock());
            let mut formatter = FormattingOptions::new()
                .create_formatter(&mut stdout);
            bvr.print(&mut formatter, opts)?;
        },
        FrontendCommand::Artifact { target: target_name, artifact, display_artifact } => {
            let target = bvr.get_target(target_name)?;
            if let Some(artifact) = artifact {
                let artifact = ArtifactType::parse(artifact)?;
                let path = target.artifact_path(artifact)
                    .ok_or_else(|| Error::NoArtifact(artifact.to_string(), target_name.to_string()))?;
                print_artifact(display_artifact, artifact, path);
            } else {
                target.artifacts_and_paths().for_each(|(artifact, path)| {
                    print_artifact(display_artifact, artifact, path);
                });
            }
        }
    }

    unsafe { close(bvr, rb)? };

    Ok(())
}

fn print_artifact(display_artifact: bool, artifact: ArtifactType, path: &Utf8Path) {
    if display_artifact {
        print!("{} ", artifact);
    }
    println!("{}", path);
}

/// Initializes ruby and beaver
pub fn execute_beaver_script<'a>(
    base_dir: impl IntoUtf8PathBuf + 'a,
    build_dir: Option<Utf8PathBuf>,
    color_enabled: Option<bool>,
    target_triple: Triple,
    opt: OptimizationMode,
    debug: bool,
    verbose: bool,

    script_file: impl AsRef<Path>,
    args: impl Iterator<Item = String>,
) -> crate::Result<(Arc<Beaver>, Arc<BeaverRubyContext>)> {
    let bvr: OnceLock<Arc<Beaver>> = OnceLock::new();

    let base_dir = base_dir.into_utf8_path_buf().map_err(|err| crate::Error::NonUTF8Path(err))?;
    let base_dir2 = base_dir.clone();
    let init_fn = OnceTake::new(move |build_dir: Option<&Utf8Path>| {
        let build_dir = base_dir2.join(build_dir.map(|s| s.as_str()).unwrap_or("build"));
        Beaver::new(
            base_dir2,
            build_dir,
            color_enabled,
            target_triple,
            opt,
            debug, verbose
        )
    });
    let get_or_init_bvr: Arc<Box<dyn Fn(Option<&Utf8Path>) -> std::result::Result<Arc<Beaver>, BeaverError> + Send + Sync>> = Arc::new(Box::new(move |build_dir| {
        bvr.get_or_try_init(|| init_fn.take().unwrap()(build_dir)).cloned()
    }));

    let rb = BeaverRubyContext::new(get_or_init_bvr.clone(), base_dir, build_dir, args)?;
    rb.execute_script(script_file)?;

    return Ok(((*get_or_init_bvr)(None)?.clone(), rb));
}

pub fn ruby_version() -> crate::Result<String> {
    beaver_ruby::version().map_err(Into::into)
}

pub fn send_socket(socket: &Utf8Path, data: &str) -> crate::Result<()> {
    socket_listener::send(socket, data)
        .map_err(|err| Error::SocketError(err))
}

/// This consumes the values inside of the Arc's. The user must make sure that
/// the values are not used after calling this function.
pub unsafe fn close(
    bvr: Arc<Beaver>,
    rb: Arc<BeaverRubyContext>
) -> crate::Result<()> {
    // Close ruby -> it holds beaver, so we close this first
    let handle = unsafe { beaver_ruby::close(rb)? };

    let bvr_raw = Arc::into_raw(bvr) as *mut Beaver;
    let bvr = unsafe { bvr_raw.read() };
    bvr.close()?;
    drop(unsafe { Arc::from_raw(bvr_raw) });
    // drop(unsafe { Arc::from_raw(bvr_raw as *const ManuallyDrop<Beaver>) });

    handle.join().map_err(|err| Error::ruby_panic(err))?;

    Ok(())
}

struct StdoutWriter<'a>(std::io::StdoutLock<'a>);

impl fmt::Write for StdoutWriter<'_> {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        self.0.write_all(s.as_bytes())
            .map_err(|_| fmt::Error)
    }
}

impl Drop for StdoutWriter<'_> {
    fn drop(&mut self) {
        _ = self.0.flush();
    }
}

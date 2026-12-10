// #![feature(const_array, const_trait_impl)]

use std::borrow::Cow;
use std::cmp::max;
use std::str::FromStr;
use std::sync::Arc;

use arg_parse::{Arg, Command, Matches, Positional, PositionalMatch};
use beaver_frontend::{FrontendCommand, OptimizationMode};
use camino::{Utf8Path, Utf8PathBuf};
use target_lexicon::Triple;

struct MainError<'a> {
    inner: Box<dyn std::fmt::Display>,
    usage: Option<Command<'a>>
}

impl<T: std::fmt::Display + 'static> From<T> for MainError<'_> {
    fn from(value: T) -> Self {
        MainError {
            inner: Box::new(value) as _,
            usage: None
        }
    }
}

fn main() {
    match run() {
        Ok(_) => {},
        Err(err) => {
            eprintln!("{}", console::style(err.inner).red());
            if let Some(cmd) = err.usage {
                eprintln!("{}", cmd.fmt_err());
            }
            std::process::exit(1);
        },
    }
}

fn run<'a>() -> Result<(), MainError<'a>> {
    // These are the arguments that can be specified when the beeaver script
    // is actually evaluated. So for commands build, run, list, etc.
    let bvr_args = [
        Arg::builder()
            .name("script-file")
            .long("script-file")
            .short('f')
            .value("FILE")
            .help("The path to the script file")
            .build(),
        Arg::builder()
            .name("build-dir")
            .long("build-dir")
            .short('b')
            .value("DIR")
            .help("The build directory. This will override any build directories set in scripts. (default: ./build)")
            .build(),
        Arg::builder()
            .name("color")
            .long("color")
            .help("Enable color output (default: automatic)")
            .build(),
        Arg::builder()
            .name("no-color")
            .long("no-color")
            .hidden(true)
            .build(),
        Arg::builder()
            .name("debug")
            .long("debug")
            .help("Print debug information")
            .hidden(true)
            .build(),
        Arg::builder()
            .name("verbosity")
            .short('v')
            .long("verbose")
            .collect_count(true)
            .help("Sets the level of verbosity")
            .build(),
        Arg::builder()
            .name("opt")
            .long("opt")
            .short('o')
            .value("OPT")
            .value_optional(true)
            .help("Optimization mode\nWhen the argument is provided, but without a value, then the optimization mode is set to release")
            .build(),
        Arg::builder()
            .name("target-triple")
            .long("target")
            .short('t')
            .value("TARGET")
            .help(format!("The target triple to compile to. e.g. {}", target_lexicon::HOST).leak())
            .build(),
        ].map(|arg| Arc::new(arg));

    let cmd = Command::builder()
        .name("beaver")
        .help("Capable build system for any project")

        .subcommand(Command::builder()
            .name("build")
            .long_name("build")
            .help("Build target(s). This is the default when no subcommand is specified")
            .as_arg(true)
            .args(bvr_args.iter().cloned())
            .positional(Positional::builder()
                .name("TARGETS")
                .help("The targets to build")
                .required(false)
                .var_args(true)
                .build())
            .collect_dash("SCRIPT-ARGS")
            .default(true)
            .build())

        .subcommand(Command::builder()
            .name("run")
            .long_name("run")
            .help("Build and run an executable target")
            .as_arg(true)
            .positional(Positional::builder()
                .name("TARGET")
                .help("The target to run. Format: [project:]target")
                .required(false)
                .build())
            .positional(Positional::builder()
                .name("ARGS")
                .help("Arguments passed to the executable to run")
                .required(false)
                .var_args(true)
                .build())
            .args(bvr_args.iter().cloned())
            .collect_dash("script-args")
            .build())

        .subcommand(Command::builder()
            .name("artifact")
            .long_name("artifact")
            .help("Get the path to an artifact of a target")
            .as_arg(true)
            .positional(Positional::builder()
                .name("TARGET")
                .help("The target to get an artifact of")
                .required(true)
                .build())
            .positional(Positional::builder()
                .name("ARTIFACT")
                .help("The artifact to list the path for (default: all artifacts)")
                .required(false)
                .build())
            .arg(Arg::builder()
                .name("display-artifact")
                .long("display-artifact")
                .short('a')
                .help("Display the artifact type before the path")
                .build())
            .args(bvr_args.iter().cloned())
            .collect_dash("script-args")
            .build())

        .subcommand(Command::builder()
            .name("list")
            .long_name("list")
            .short_name('l')
            .help("Print the projects available, the targets associated with those projects and any other information requested")
            .as_arg(true)
            .arg(Arg::builder()
                .name("informational")
                .long("info")
                .short('i')
                .help("Print information about the projects and targets like homepage, base directory, build directory, ...")
                .build())
            .arg(Arg::builder()
                .name("informational-project")
                .long("info-project")
                .help("Print information about the projects like homepage, base directory, build directory, ...")
                .build())
            .arg(Arg::builder()
                .name("informational-target")
                .long("info-target")
                .help("Print information about the targets like homepage, description, version, ...")
                .build())
            .arg(Arg::builder()
                .name("no-targets")
                .long("no-targets")
                .help("Don't print targets")
                .build())
            .arg(Arg::builder()
                .name("target-type")
                .long("target-type")
                .short('y')
                .help("Print the target type next to the target (lib/exe)")
                .build())
            .arg(Arg::builder()
                .name("target-language")
                .long("target-language")
                .short('l')
                .help("Print the target's language next to the target")
                .build())
            .arg(Arg::builder()
                .name("artifacts")
                .long("artifacts")
                .short('a')
                .help("Print the artifacts that each target produces")
                .build())
            .arg(Arg::builder()
                .name("artifacts-path")
                .long("artifacts-path")
                .short('p')
                .help("Print the path to each artifact next to the name of the artifacts")
                .build())
            .arg(Arg::builder()
                .name("dependencies")
                .long("dependencies")
                .short('d')
                .help("Print the direct dependencies of each target")
                .build())
            .arg(Arg::builder()
                .name("dependencies-recursive")
                .long("dependencies-recursive")
                .short('r')
                .help("Print the dependencies recursively")
                .build())
            .args(bvr_args.iter().cloned())
            .collect_dash("script-args")
            .build())

            // TODO: clean

        .subcommand(Command::builder()
            .name("help")
            .long_name("help")
            .short_name('h')
            .help("Prints this help message or the help message for a specific subcommand")
            .as_arg(true)
            .positional(Positional::builder()
                .name("SUBCOMMAND")
                .help("The subcommand to print the help message for")
                .required(false)
                .build())
            .build())

        .subcommand(Command::builder()
            .name("version")
            .long_name("version")
            .short_name('V')
            .help("Prints the version of beaver and the ruby version that it is currently linked to")
            .as_arg(true)
            .build())

        .subcommand(Command::builder()
            .name("internal")
            .long_name("internal")
            .as_arg(true)
            .subcommand(Command::builder()
                .name("callback")
                .long_name("callback")
                .positional(Positional::builder()
                    .name("socket")
                    .required(true)
                    .build())
                .positional(Positional::builder()
                    .name("target-name")
                    .required(true)
                    .build())
                .build())
            .build())

        .build();

    let matches = match cmd.parse(std::env::args().map(Cow::Owned)) {
        Ok(matches) => matches,
        Err(msg) => {
            return Err(MainError {
                inner: Box::new(msg),
                usage: Some(cmd)
            })
        },
    };

    let subcmd = matches.subcmd().unwrap();

    match subcmd.cmd() {
        "build" => call_frontend(FrontendCommand::Build {
                targets: subcmd.positional("TARGETS").map(|m| m.iter())
            }, &subcmd)?,
        "run" => call_frontend(FrontendCommand::Run {
            target: subcmd.positional("TARGET").map(|m| m.as_str()),
            args: subcmd.positional("ARGS").map(|m| m.iter()),
        }, &subcmd)?,
        "list" => call_frontend(FrontendCommand::List(beaver_frontend::PrintOptions {
            informational_project: subcmd.arg("informational").map(|_| true)
                .or(subcmd.arg("informational-project").map(|_| true))
                .unwrap_or(false),
            informational_target: subcmd.arg("informational").map(|_| true)
                .or(subcmd.arg("informational-target").map(|_| true))
                .unwrap_or(false),
            targets: subcmd.arg("no-targets").map(|_| false).unwrap_or(true),
            target_type: subcmd.arg("target-type").map(|_| true).unwrap_or(false),
            target_language: subcmd.arg("target-language").map(|_| true).unwrap_or(false),
            artifacts: subcmd.arg("artifacts").map(|_| true).unwrap_or(false),
            artifact_path: subcmd.arg("artifacts-path").map(|_| true).unwrap_or(false),
            dependencies: subcmd.arg("dependencies").map(|_| true).unwrap_or(false),
            dependencies_recursive: subcmd.arg("dependencies-recursive").map(|_| true).unwrap_or(false),
        }), subcmd)?,
        "help" => {
            match subcmd.positional("SUBCOMMAND") {
                Some(PositionalMatch::Str(name)) => {
                    let Some(help) = cmd.fmt_subcommand_help(name) else {
                        return Err(MainError {
                            inner: Box::new(format!("Unknown subcommand {}", name)),
                            usage: Some(cmd)
                        });
                    };
                    println!("{}", help);
                },
                None => println!("{}", cmd.fmt_help()),
                Some(PositionalMatch::Vec(_)) => unreachable!(),
            }
        },
        "artifact" => call_frontend(FrontendCommand::Artifact {
            target: subcmd.positional("TARGET").unwrap().as_str(),
            artifact: subcmd.positional("ARTIFACT").map(|v| v.as_str()),
            display_artifact: subcmd.arg("display-artifact").is_some()
        }, subcmd)?,
        "version" => {
            println!("Beaver v{}", env!("CARGO_PKG_VERSION"));
            println!("Ruby v{}", beaver_frontend::ruby_version()?);
        },
        "internal" => call_internal(subcmd.subcmd().unwrap())?,
        cmd => return Err(format!("{} is not a subcommand", cmd).into())
    }

    Ok(())
}

fn call_frontend<'a>(cmd: FrontendCommand, args: &Matches<'_>) -> Result<(), MainError<'a>> {
    let flag_color = args.arg("color");
    let flag_no_color = args.arg("color");
    let color = flag_color.map(|_| true)
        .or(flag_no_color.map(|_| false))
        .unwrap_or_else(|| console::colors_enabled());

    #[cfg(debug_assertions)]
    let default_log_filter = log::LevelFilter::Trace;
    #[cfg(not(debug_assertions))]
    let default_log_filter = log::LevelFilter::Warn;

    let debug = args.arg("debug").map(|_| true).unwrap_or(false);
    let verbosity_level = if debug {
        3
    } else {
        args.arg("verbosity").map(|v| v.as_count()).unwrap_or(0)
    };

    let verbosity_log_fileter = match verbosity_level {
        0 => log::LevelFilter::Off,
        1 => log::LevelFilter::Info,
        2 => log::LevelFilter::Debug,
        3.. => log::LevelFilter::Trace,
    };

    let log_filter = max(default_log_filter, verbosity_log_fileter);

    colog::default_builder() // TODO: color disable if color == false
        .filter(None, log_filter)
        .init();

    let opt = args.arg("opt")
        .map(|v| v.as_value())
        .map(|str| OptimizationMode::try_from(str))
        .transpose()?
        .unwrap_or(OptimizationMode::Debug);

    let triple = args.arg("target-triple")
        .map(|v| v.as_value())
        .map(|str| Triple::from_str(str))
        .transpose()?
        .unwrap_or(Triple::host());

    let script_args = args.trailing();

    let bvr_base_dir = Utf8PathBuf::from_path_buf(std::env::current_dir()
        .map_err(MainError::from)?)
        .expect("Non UTF8 current directory");

    let script_file = args.arg("script-file")
        .map(|v| bvr_base_dir.as_path().join(v.as_value()))
        .or_else(|| {
            let p = bvr_base_dir.as_path().join("beaver.rb");
            if p.exists() { Some(p) } else { None }
        }).ok_or("Couldn't find a beaver script file (beaver.rb) in the current directory. You can also specify the filename using `--file <FILE>`")?;

    let build_dir = args.arg("build-dir")
        .map(|v| bvr_base_dir.as_path().join(v.as_value()));

    beaver_frontend::beaver(
        bvr_base_dir,
        build_dir,
        Some(color),
        triple,
        opt,
        debug,
        verbosity_level > 0,
        script_file.as_path(),
        script_args.into_iter().map(|v| v.to_string()),
        cmd
    )?;

    Ok(())
}

fn call_internal<'a>(subcmd: &Matches<'a>) -> Result<(), MainError<'a>> {
    match subcmd.cmd() {
        "callback" => {
            let target = subcmd.positional("target-name").unwrap();
            let socket = subcmd.positional("socket").unwrap();
            beaver_frontend::send_socket(Utf8Path::new(socket.as_str()), target.as_str())?;
        },
        _ => panic!("Invalid internal command")
    }

    Ok(())
}

#![feature(formatting_options)]

use std::collections::LinkedList;
use std::ffi::OsString;
use std::fmt::FormattingOptions;
use std::io::Write;
use std::path::Path;
use std::str::FromStr;
use std::sync::Arc;

use beaver::target::TargetRef;
use beaver::{Beaver, BeaverError, OptimizationMode, PrintOptions};
use clap::{arg, Arg, ArgAction, ArgMatches, Command, ValueHint};
use lazy_static::lazy_static;
use log::*;
use target_lexicon::Triple;

include!(concat!(env!("OUT_DIR"), "/rb_const_gen.rs"));

lazy_static! {
    static ref default_opt_mode: OsString = Into::<OsString>::into(OptimizationMode::default());
    static ref release_opt_mode: OsString = Into::<OsString>::into(OptimizationMode::Release);
    static ref default_target: OsString = OsString::from(Triple::host().to_string());
}

struct MainError {
    inner: Box<dyn std::error::Error + 'static>
}

impl<E: std::error::Error + 'static> From<E> for MainError {
    fn from(value: E) -> Self {
        Self { inner: Box::new(value) }
    }
}

impl std::fmt::Debug for MainError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&console::style(format!("{}", self.inner.as_ref())).red().to_string())
    }
}

impl std::fmt::Display for MainError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&console::style(format!("{}", self.inner.as_ref())).red().to_string())
    }
}

struct TripleParseError {
    inner: target_lexicon::ParseError
}

impl std::error::Error for TripleParseError {}
impl std::fmt::Debug for TripleParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Debug::fmt(&self.inner, f)
    }
}
impl std::fmt::Display for TripleParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(&self.inner, f)
    }
}

#[derive(Debug)]
struct CliError(String);

impl std::error::Error for CliError {}
impl std::fmt::Display for CliError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

fn main() {
    match _main() {
        Ok(_) => {},
        Err(err) => {
            eprintln!("{}", err);
            std::process::exit(1);
        },
    }
}

fn _main() -> Result<(), MainError> {
    let build_args = [
        arg!(-o --opt [OPT] "Optimization mode")
            .default_value(default_opt_mode.as_os_str())
            .default_missing_value(release_opt_mode.as_os_str())
            .value_hint(ValueHint::Other)
            .long_help("Optimization mode
When the argument is provided, but without a value, then the optimization mode is set to release")
            .value_parser(["debug", "release"])
            .ignore_case(true)
            .help_heading("Build options"),
        Arg::new("target-triple")
            .short('t')
            .long("target")
            .value_name("TARGET")
            .value_hint(ValueHint::Other)
            .help("The target to compile to")
            .help_heading("Build options")
            .default_value(default_target.as_os_str())
    ];

    let matches = Command::new("beaver")
        .author("Jonas Everaert")
        .version(VERSION)
        .long_version(LONG_VERSION) // TODO: ninja version
        .propagate_version(true)
        .about("Reliable, powerful build system")

        // Global arguments
        .arg(Arg::new("script-file")
            .short('f')
            .long("script-file")
            .value_name("FILE")
            .value_hint(ValueHint::FilePath)
            .help("The path to the script file")
            .global(true))
        .arg(arg!(--color "Enable color output (default: automatic)")
            .global(true))
        .arg(Arg::new("no-color")
            .long("no-color")
            .action(ArgAction::SetTrue)
            .conflicts_with("color")
            .hide(true)
            .global(true))
        .arg(arg!(--debug "Print debug information")
            .hide_short_help(true)
            .global(true))
        .arg(Arg::new("verbosity")
            .short('v')
            .long("verbose")
            .action(ArgAction::Count)
            .help("Sets the level of verbosity")
            .global(true))

        // Build arguments
        .args(build_args.iter())
        .arg(arg!([targets]... "Target(s) to build")
            .long_help("Target(s) to build\nWhen no targets are passed, all targets in the current project are built."))

        // Var args passed to script
        .arg(arg!([args]... "Arguments passed to the build script")
            .required(false)
            .last(true)
            .global(true))

        // Subcommands
        .subcommand(Command::new("run")
            .about("Build and run an executable target")
            .arg(arg!([target] "The target to run. Format: [project:]target"))
            .arg(arg!([args]... "Arguments passed to the executable to run"))
            .args(build_args.iter()))

        .subcommand(Command::new("clean")
            .about("Clean the project")
            .long_about("Clean the project. By default this command will clean all projects, unless a specific project is passed as an argument to this command")
            .arg(arg!([projects]... "The projects to clean")
                .long_help("The projects to clean. When not passed, will clean all projects")))

        .subcommand(Command::new("list")
            .about("List projects and targets from the script file")
            .long_about("List projects and targets from the script file. This will execute the script file, but not any pre-phase hooks")
            .arg(arg!(-a --artifacts "Display the types of artifacts each target produces"))
            .arg(arg!(-d --dependencies "Display the dependencies of each target"))
            .arg(arg!(--"dependencies-recursive" "Display the dependencies and all the dependencies' dependencies recursively"))
            .arg(arg!(--"dependency-flags" "Display the cflags and linker flags of the dependencies"))
            .arg(arg!(-s --sources "Display the sources of each target"))
            .arg(arg!(-l --languages "Display all the languages being linked to, this is deferred recursively from the dependencies"))
            .arg(arg!(-f --flags "Display the cflags and linker flags defined for the target"))
            .args(build_args.iter()))


        .get_matches();

    run_cli(&matches)
}

// struct DebugLoggingStyle;

// impl CologStyle for DebugLoggingStyle {
//     fn format(&self, buf: &mut env_logger::fmt::Formatter, record: &log::Record<'_>) -> Result<(), std::io::Error> {
//         // colog::format::default_format(self, buf, record)
//         writeln!(buf, "{:?}", record)
//     }
// }

fn run_cli(matches: &ArgMatches) -> Result<(), MainError> {
    let debug = matches.get_one::<bool>("debug").unwrap();

    let mut clog = colog::default_builder();

    #[cfg(debug_assertions)] { clog.filter(None, log::LevelFilter::Trace); }
    #[cfg(not(debug_assertions))] { clog.filter(None, log::LevelFilter::Warn); }
    if let Ok(value) = std::env::var("BEAVER_LOG") {
        clog.filter(None, log::LevelFilter::from_str(&value)?);
    }

    clog.filter(Some("sled"), log::LevelFilter::Warn);

    // clog.format(colog::formatter(DebugLoggingStyle));

    let verbosity = if *debug { 3 } else { matches.get_count("verbosity") };
    #[cfg(not(debug_assertions))] {
        match verbosity {
            0 => {},
            1 => { clog.filter(None, log::LevelFilter::Info); },
            2 => { clog.filter(None, log::LevelFilter::Debug); },
            3.. => { clog.filter(None, log::LevelFilter::Trace); },
        }
    }

    clog.init();

    // Look for any of these files, in this order
    let filenames = ["beaver.rb", "Beaverfile", "build.rb", "make.rb"];
    let script_file = match matches.get_one::<String>("script-file") {
        Some(file) => Path::new(file),
        None => {
            let filename = filenames.iter().find(|filename| {
                let path = Path::new(filename);
                path.exists()
            });
            let Some(filename) = filename else {
                return Err(MainError { inner: Box::new(CliError(format!(
                    "Couldn't find a beaver script file in the current directory. Possible filenames are {}. Alternatively you can specify the filename using `--file <FILE>`",
                    filenames.map(|filename| format!("'{}'", filename)).join(", ")
                ))) });
            };
            Path::new(filename)
        }
    };

    let flag_color = matches.get_flag("color");
    let flag_no_color = matches.get_flag("no-color");
    if flag_color == true && flag_no_color == true { warn!("Both --color and --no-color are specified. --color will get priority") };
    let color = if flag_color == false && flag_no_color == false { None } else { Some(flag_color || !flag_no_color) };
    let color = if let Some(color) = color {
        console::set_colors_enabled(color);
        console::set_colors_enabled_stderr(color);
        color
    } else {
        console::colors_enabled()
    };

    let script_args = matches.get_many::<String>("args");
    let script_args = if let Some(args) = script_args {
        LinkedList::from_iter(args.into_iter().map(|str| str.clone()))
    } else {
        LinkedList::new()
    };

    // build args
    let opt = match matches.subcommand() {
        None => OptimizationMode::try_from(matches.get_one::<String>("opt").unwrap().as_str())?,
        Some(("run", matches)) => OptimizationMode::try_from(matches.get_one::<String>("opt").unwrap().as_str())?,
        _ => OptimizationMode::default()
    };

    let target = matches.get_one::<String>("target-triple").unwrap();
    let target = Triple::from_str(target).map_err(|err| TripleParseError { inner: err })?;

    let subcommand_match = matches.subcommand();
    let subcommand = subcommand_match.map(|(subcommand, _)| subcommand).unwrap_or("build");

    // Execute script
    let beaver = Arc::new(Beaver::new(
        Some(color),
        opt,
        verbosity != 0,
        *debug,
        // Triple::host()
        target
    )?);
    let beaver_weak = Arc::downgrade(&beaver);
    let ctx = unsafe { beaver_ruby::execute_script(script_file, script_args, &beaver_weak, subcommand)? };

    let res = run_cli_comand(beaver, *debug, matches, subcommand_match, ctx.clone());

    beaver_ruby::flush(ctx.as_ref())?;
    drop(ctx);

    let beaver = res?;
    drop(beaver);

    Ok(())
}

fn run_cli_comand(
    beaver: Arc<Beaver>,
    debug: bool,
    matches: &ArgMatches,
    subcommand_match: Option<(&str, &ArgMatches)>,
    ctx: Arc<beaver_ruby::BeaverRubyContext<'static>>
) -> Result<Beaver, MainError> {
    if debug {
        let mut str = String::new();
        beaver.fmt_debug(&mut str)?;
        eprintln!("{}", str);
    }

    // Execute subcommand
    match subcommand_match {
        None => { // build / cmd
            match matches.get_many::<String>("targets") {
                Some(targets) => {
                    assert!(targets.len() > 0);
                    let mut targets = targets.peekable();

                    if beaver.has_command(targets.peek().unwrap())? {
                        for command in targets {
                            beaver.run_command(command)?;
                        }
                    } else {
                        beaver.build_all(&targets.into_iter().map(|target_name| {
                            beaver.parse_target_ref(target_name)
                        }).collect::<Result<Vec<TargetRef>, BeaverError>>()?)?;
                    }
                },
                None => {
                    if beaver.projects()?.len() > 0 {
                        beaver.build_current_project()?;
                    }
                }
            }
        },
        Some(("run", matches)) => {
            let target_name: Option<&String> = matches.get_one("target");
            let args = matches.get_many::<String>("args");
            match target_name {
                Some(target_name) => {
                    let target = beaver.parse_target_ref(target_name)?;
                    if let Some(args) = args {
                        beaver.run(target, args)?;
                    } else {
                        beaver.run(target, [OsString::new();0].iter())?;
                    }
                },
                None => {
                    if let Some(args) = args {
                        beaver.run_default(args)?
                    } else {
                        beaver.run_default([OsString::new();0].iter())?
                    }
                }
            }
        },
        Some(("list", _)) => {
            let matches = matches.subcommand_matches("list").unwrap();
            let artifacts = matches.get_flag("artifacts");
            let dependencies = matches.get_flag("dependencies");
            let sources = matches.get_flag("sources");
            let dependencies_recursive = matches.get_flag("dependencies-recursive");
            let dependency_flags = matches.get_flag("dependency-flags");
            let languages = matches.get_flag("languages");
            let flags = matches.get_flag("flags");

            let print_options = PrintOptions {
                artifacts,
                dependencies,
                dependencies_recursive,
                dependency_flags,
                languages,
                sources,
                flags
            };
            let mut stdout = StdoutWrapper(std::io::stdout().lock());
            let mut formatter = FormattingOptions::new().create_formatter(&mut stdout);
            beaver.print(&mut formatter, print_options)?;
        },
        Some(("clean", matches)) => {
            if let Some(_projects) = matches.get_many::<String>("projects") {
                unimplemented!("Explicit project cleaning")
            } else {
                beaver.clean()?
            }
        },
        Some((subcommand_name, _)) => {
            unreachable!("Invalid subcommand {subcommand_name}")
        }
    }

    if ctx.has_args() {
        warn!("Unused arguments: {:?}", *ctx.args());
    }

    // println!("beaver strong count: {}", Arc::strong_count(&beaver));
    // unsafe { beaver_ruby::cleanup() };
    let beaver = match Arc::try_unwrap(beaver) {
        Ok(beaver) => beaver,
        Err(_) => panic!("Couldn't close beaver gracefully: more than one strong reference remains")
    };

    Ok(beaver)
}

struct StdoutWrapper<'a>(std::io::StdoutLock<'a>);

impl<'a> std::fmt::Write for StdoutWrapper<'a> {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        self.0.write(s.as_bytes()).unwrap();
        Ok(())
    }
}

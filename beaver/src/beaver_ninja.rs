use std::process::{Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::nonpoison::Mutex;

use log::*;
use rayon::prelude::*;
use socket_listener::SocketListener;
use utils::path::IntoUtf8PathBuf;

use crate::backend::ninja;
use crate::phase_hook::{Phase, PhaseStep};
use crate::target::Target;
use crate::{Beaver, BeaverError, tools};

// #[ouroboros::self_referencing]
// struct FragmentsResult<'a> {
//     targets: Vec<(Box<dyn Deref<Target = Vec<Arc<Target>>> + 'a>,)>,
// }
//
impl Beaver {
    /// This can only be called once per session. Builds the build.ninja file
    /// for all projects defined in Beaver
    pub(crate) fn write_ninja_file(&self) -> crate::Result<()> {
        trace!("Writing ninja file...");

        let projects = self.projects();
        let enable_unix_socket: AtomicBool = false.into();
        // hold targets for as long as writer lives
        let targets = boxcar::Vec::new();
        let writer = Mutex::new(ninja::Writer::default());

        projects
            .par_iter()
            .try_for_each(|proj| -> crate::Result<()> {
                let idx = targets.push(proj.targets()?.clone());

                targets[idx]
                    .par_iter()
                    .try_for_each(|target| -> crate::Result<()> {
                        if target.requires_unix_socket() {
                            enable_unix_socket.store(true, Ordering::Relaxed);
                        }

                        let make_frag = target.ninja_fragment.take().unwrap();
                        let frag = make_frag(self, &target, &proj.base_dir)?;
                        writer.lock().merge(frag);

                        Ok(())
                    })
            })?;

//         // TODO: resolve targets in parallel
//         // Collect all targets
//         let mut targets = Vec::new();
//         for proj in self.projects().iter() {
//             for target in proj.targets()?.iter() {
//                 if target.requires_unix_socket() {
//                     enable_unix_socket = true;
//                 }
//                 targets.push((proj.clone(), target.clone()));
//             }
//         }
//
//         let fragments: Vec<ninja::Fragment> = targets.par_iter()
//             .map(|(proj, target): &(Arc<Project>, Arc<Target>)| {
//                 let make_frag = target.ninja_fragment.take().unwrap();
//                 make_frag(self, &target, &proj.base_dir)
//             }).collect::<crate::Result<Vec<_>>>()?;
//
//         let mut writer = ninja::Writer::default();

        let mut writer = writer.lock();

        if enable_unix_socket.load(Ordering::Relaxed) {

            let current_exe = std::env::current_exe()
                .map_err(|err| BeaverError::io(err, "while getting current exe path"))?
                .into_utf8_path_buf()
                .map_err(|err| BeaverError::NonUTF8Path(err))?
                .into_string();
            writer.add_var("beaver".into(), current_exe.into());

            let sock = self.temp_dir()?.join("sock");
            let sock_str = sock.to_string();
            self.unix_socket_file.set(sock).unwrap();
            writer.add_var("callback_socket".into(), sock_str.into());

            writer.add_pool(ninja::Pool {
                name: "callback".into(),
                depth: 1,
            });
        }

        writer.add_pool(ninja::Pool {
            name: "external".into(),
            depth: self.external_depth
        });

        // for frag in fragments {
        //     writer.merge(frag);
        // }

        writer.write(self.ninja_file())
    }

    fn ninja<'a>(
        &self,
        verbose: bool,
        debug: bool,
        ninja_args: impl Iterator<Item = &'a str>,
        capture: bool,
    ) -> crate::Result<Option<Vec<u8>>> {
        let ninja_file = self.ninja_file();

        let mut cmd = Command::new(tools::NINJA.get());
        cmd.current_dir(self.base_dir());

        if capture {
            cmd.stdout(Stdio::piped());
            cmd.stderr(Stdio::piped());
        }

        cmd.args([
            "-C", self.base_dir().as_str(),
            "-f", ninja_file.as_str(),
        ]);

        if verbose {
            cmd.arg("-v");
        }

        if debug {
            cmd.args(["-d", "explain"]);
        }

        cmd.args(ninja_args);

        let mut resolve = move || {
            trace!("Executing ninja: {:?}", &cmd);

            if capture {
                let output = cmd.output().map_err(|err| BeaverError::io(err, "while invoking ninja"))?;
                check_status(output.status, Some(&output.stderr))?;
                Ok(Some(output.stdout))
            } else {
                let status = cmd.status().map_err(|err| BeaverError::io(err, "while invoking ninja"))?;
                check_status(status, None)?;
                Ok(None)
            }
        };

        if let Some(socket_file) = self.unix_socket_file.get() {
            if socket_file.exists() {
                std::fs::remove_file(socket_file).map_err(|err| BeaverError::io(err, "while removing previous socket file"))?;
            }
            let sock = SocketListener::bind(socket_file).map_err(|err| BeaverError::io(err, "while opening unix socket"))?;

            sock.listen_until(|target_name| {
                self.get_target(target_name)
                    .and_then(|target| target.call_callback())
            }, resolve)
        } else {
            resolve()
        }
    }

    pub fn build_without_hooks(&self, targets: &[Arc<Target>]) -> crate::Result<()> {
        if targets.len() == 0 {
            let proj = match self.get_current_project() {
                Ok(proj) => proj,
                Err(err) => {
                    match err {
                        BeaverError::NoProjectWithId(0) => {},
                        _ => panic!("Got unexpected error from get_current_project (bug)")
                    }
                    trace!("No project defined, not building anything.");
                    return Ok(());
                },
            };
            let targets = proj.targets()?;
            let targets = targets.iter()
                .map(|target| target.ninja_name.as_str());
            self.build_ninja_iter(targets)?;
        } else {
            let targets = targets.iter()
                .map(|target| target.ninja_name.as_str());
            self.build_ninja_iter(targets)?;
        }

        Ok(())
    }

    pub fn build(&self, targets: &[Arc<Target>]) -> crate::Result<()> {
        self.hooks().run(Phase::Pre, PhaseStep::Build)?;
        self.build_without_hooks(targets)?;
        self.hooks().run(Phase::Post, PhaseStep::Build)
    }

    fn build_ninja_iter<'a>(&self, targets: impl Iterator<Item = &'a str>) -> crate::Result<()> {
        self.ninja(self.verbose, self.debug, targets, false)?;
        self.ninja(self.verbose, self.debug, ["-t", "cleandead"].into_iter(), false)?;

        Ok(())
    }

    pub fn ninja_rules(&self) -> crate::Result<Vec<String>> {
        trace!("Getting rules from ninja file {}", self.ninja_file());

        let output = self.ninja(self.verbose, self.debug, ["-t", "rules"].into_iter(), true)?.unwrap();
        let output = str::from_utf8(&output).unwrap();

        Ok(output.split_terminator("\n")
            .map(|s| s.trim())
            .map(|s| s.to_string())
            .collect())
    }

    pub fn ninja_inputs(&self) -> crate::Result<Vec<String>> {
        let output = self.ninja(self.verbose, self.debug, ["-t", "inputs"].into_iter(), true)?.unwrap();
        let output = str::from_utf8(&output).unwrap();

        Ok(output.split_terminator("\n")
            .map(|s| s.trim())
            .map(|s| s.to_string())
            .collect())
    }

    pub fn ninja_commands(&self) -> crate::Result<Vec<String>> {
        let output = self.ninja(self.verbose, self.debug, ["-t", "inputs"].into_iter(), true)?.unwrap();
        let output = str::from_utf8(&output).unwrap();

        Ok(output.split_terminator("\n")
            .map(|s| s.trim())
            .map(|s| s.to_string())
            .collect())
    }

    pub fn ninja_graph(&self) -> crate::Result<String> {
        let output = self.ninja(self.verbose, self.debug, ["-t", "graph"].into_iter(), true)?.unwrap();
        Ok(String::from_utf8(output).unwrap())
    }

    pub fn ninja_query<'a>(&self, queries: impl Iterator<Item = &'a str>) -> crate::Result<Vec<NinjaQuery>> {
        let output = self.ninja(
            self.verbose, self.debug,
            ["-t", "query"].into_iter().chain(queries),
            true
        )?.unwrap();
        return Ok(NinjaQuery::parse(str::from_utf8(&output).unwrap()));
    }
}

#[derive(Debug, Default, PartialEq, Clone)]
pub struct NinjaQuery {
    pub name: String,
    pub input: NinjaQueryInput,
    pub outputs: Vec<String>,
}

#[derive(Debug, Default, PartialEq, Clone)]
pub struct NinjaQueryInput {
    pub rule: String,
    pub inputs: Vec<String>,
}

impl NinjaQuery {
    fn parse(s: &str) -> Vec<Self> {
        if s.len() == 0 { return vec![]; }

        let mut output = Vec::new();
        let mut current = NinjaQuery::default();

        #[derive(PartialEq, Eq)]
        enum ParsingState {
            Name,
            Input,
            InputList,
            OutputsList
        }

        let mut lines = s.lines();
        let mut state = ParsingState::Name;

        while let Some(line) = lines.next() {
            if state == ParsingState::OutputsList && !line.starts_with(" ") {
                state = ParsingState::Name;
                output.push(current);
                current = NinjaQuery::default();
            }

            match state {
                ParsingState::Name => {
                    current.name = line[..line.len() - 1].to_string();
                    state = ParsingState::Input;
                },
                ParsingState::Input => {
                    let mut l = line.splitn(2, ":");
                    let input = l.next();
                    assert_eq!(input, Some("  input"));
                    let rule = l.next();
                    current.input.rule = rule.unwrap().trim().to_string();
                    assert_eq!(l.next(), None);
                    state = ParsingState::InputList;
                },
                ParsingState::InputList => {
                    if line.starts_with("  outputs:") {
                        state = ParsingState::OutputsList;
                    } else {
                        current.input.inputs.push(line.trim().to_string());
                    }
                },
                ParsingState::OutputsList => {
                    current.outputs.push(line.trim().to_string());
                }
            }
        }

        if state == ParsingState::OutputsList {
            output.push(current);
        }

        return output;
    }
}

fn check_status(exit_status: ExitStatus, stderr: Option<&[u8]>) -> crate::Result<()> {
    if !exit_status.success() {
        return Err(BeaverError::ProcessNonZeroExitStatus {
            status: exit_status,
            process: "ninja".into(),
            error: stderr.map(|b| String::from_utf8(b.to_vec()).unwrap()),
        });
    } else {
        return Ok(());
    }
}

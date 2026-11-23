use std::process::{Command, ExitStatus, Stdio};
use std::sync::Arc;

use log::*;
use rayon::prelude::*;

use crate::backend::ninja;
use crate::project::Project;
use crate::target::Target;
use crate::{Beaver, BeaverError, tools};

impl Beaver {
    /// This can only be called once per session. Builds the ninja.build file
    /// for all projects defined in Beaver
    pub(crate) fn write_ninja_file(&self) -> crate::Result<()> {
        trace!("Writing ninja file...");

        // Collect all targets
        let mut targets = Vec::new();
        for proj in self.projects().iter() {
            for target in proj.targets().iter() {
                targets.push((proj.clone(), target.clone()));
            }
        }

        let fragments: Vec<ninja::Fragment> = targets.par_iter()
            .map(|(proj, target): &(Arc<Project>, Arc<Target>)| {
                let make_frag = target.ninja_fragment.take().unwrap();
                make_frag(self, &target, &proj.base_dir)
            }).collect::<crate::Result<Vec<_>>>()?;

        let mut writer = ninja::Writer::default();
        for frag in fragments {
            writer.merge(frag);
        }

        writer.write(self.ninja_file())
//
//         let cpus = std::thread::available_parallelism()
//             .unwrap_or_else(|_| NonZero::new(16_usize).unwrap())
//             .into();
//
//         let sem = tokio::sync::Semaphore::new(cpus);
//         let (tx, mut rx) = tokio::sync::mpsc::channel::<crate::Result<ninja::Fragment>>(cpus);
//
//         let mut scope = unsafe { TokioScope::<()>::create(async_scoped::spawner::use_tokio::Tokio) };
//
//         for (proj, target) in targets.iter() {
//             let tx = tx.clone();
//             let sem = &sem;
//             scope.spawn(async move {
//                 // Only spawn cpus amount of tasks at a time
//                 let _permit = sem.acquire().await.expect("semaphore closed");
//                 let make_frag = target.ninja_fragment.take().unwrap();
//                 let res = make_frag(self, &target, &proj.base_dir).await;
//                 tx.send(res).await.expect("channel closed");
//             });
//         }
//         drop(tx);
//
//         let mut writer = ninja::Writer::default();
//         let mut err = None;
//         while let Some(result) = rx.recv().await {
//             match result {
//                 Ok(frag) => writer.merge(frag),
//                 Err(e) => { err.get_or_insert(e); }
//             }
//         }
//
//         scope.collect().await;
//
//         if let Some(e) = err {
//             return Err(e);
//         }

        // writer.write(self.ninja_file()).await
    }

    fn ninja<'a>(
        &self,
        verbose: bool,
        debug: bool,
        ninja_args: impl Iterator<Item = &'a str>,
        capture: bool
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

        if capture {
            let output = cmd.output().map_err(|err| BeaverError::io(err, "while invoking ninja"))?;
            check_status(output.status, Some(&output.stderr))?;
            Ok(Some(output.stdout))
        } else {
            let status = cmd.status().map_err(|err| BeaverError::io(err, "while invoking ninja"))?;
            check_status(status, None)?;
            Ok(None)
        }
    }

    pub fn build(&self, targets: &[Arc<Target>]) -> crate::Result<()> {
        let targets = targets.iter()
            .map(|target| target.ninja_name.as_str());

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
        return Err(BeaverError::ProcessNonZeroExitStatus(exit_status, "ninja".into(), stderr.map(|b| String::from_utf8(b.to_vec()).unwrap())));
    } else {
        return Ok(());
    }
}

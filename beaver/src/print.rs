use std::cell::OnceCell;
use std::collections::HashSet;
use std::fmt::Write;

use console::style;
use itertools::Itertools;

use crate::{Beaver, BeaverError};
use crate::target::{ArtifactType, Dependency};
use crate::traits::{Project, Target};

#[derive(Default)]
pub struct PrintOptions {
    pub artifacts: bool,
    pub dependencies: bool,
    pub dependencies_recursive: bool,
    pub dependency_flags: bool,
    pub languages: bool,
    pub sources: bool,
    pub flags: bool,
}

impl Beaver {
    pub fn print(&self, f: &mut std::fmt::Formatter<'_>, options: PrintOptions) -> std::fmt::Result {
        let projects = self.projects().unwrap();
        for project in projects.iter() {
            if self.current_project_index().unwrap() == project.id().unwrap() && self.color_enabled() {
                f.write_fmt(format_args!("{}", style(project.name()).blue()))?;
            } else {
                f.write_str(project.name())?;
            }
            f.write_str("\n")?;

            for target in project.targets().unwrap().iter() {
                let mut _attrs = OnceCell::new();
                let attrs = || {
                    _attrs.get_or_init(|| target.debug_attributes())
                };

                f.write_fmt(format_args!("  {}", target.name()))?;
                if options.artifacts {
                    f.write_fmt(format_args!(" ({})", target.artifacts().iter().map(|artifact| match artifact {
                        ArtifactType::Library(library_artifact_type) => library_artifact_type.to_string(),
                        ArtifactType::Executable(executable_artifact_type) => executable_artifact_type.to_string(),
                    }).collect::<Vec<_>>().join(", ")))?;
                }
                f.write_str("\n")?;

                if options.flags {
                    let flags = attrs().iter()
                        .sorted()
                        .filter(|attr| attr.0 == "cflags" || attr.0 == "linker_flags");
                    for flag in flags {
                        f.write_fmt(format_args!("    {}: {}\n", flag.0, flag.1))?;
                    }
                }

                if options.dependencies_recursive || options.languages {
                    let mut deps_visited = HashSet::new();
                    let mut deps = Vec::new();
                    let mut language_set = HashSet::new();
                    target.collect_unique_dependencies_and_languages(&mut deps_visited, &mut deps, &mut language_set, &self).unwrap();

                    if options.dependencies_recursive {
                        f.write_str("    All dependencies:\n")?;
                        for dep in deps.iter() {
                            self.print_fmt_dependency(f, &dep, &options, "      - ", "\n")?;
                            self.print_fmt_dependency_flags(f, &dep, "        - ", "\n")?;
                        }
                    }

                    if options.languages {
                        f.write_str("    Links to languages: ")?;
                        f.write_str(&language_set.iter().map(|lang| format!("{:?}", lang)).join(","))?;
                    }
                }

                if options.dependencies {
                    match target.dependencies() {
                        Ok(dependencies) => {
                            if dependencies.len() > 0 {
                                f.write_str("    Dependencies:\n")?;
                                for dependency in dependencies.iter() {
                                    self.print_fmt_dependency(f, dependency, &options, "      - ", "\n")?;
                                }
                            }
                        },
                        Err(err) => f.write_fmt(format_args!("    Couldn't fetch dependencies: {}\n", err))?
                    }
                }

                if options.sources {
                    if let Some(sources) = attrs().iter()
                        .find(|(k, _)| *k == "sources")
                        .map(|(_, v)| v.clone())
                    {
                        f.write_fmt(format_args!("    Sources: {}\n", sources))?;
                    }
                }
            }
        }

        Ok(())
    }

    fn print_fmt_dependency(&self, f: &mut std::fmt::Formatter<'_>, dependency: &Dependency, options: &PrintOptions, prefix: &str, postfix: &str) -> std::fmt::Result {
        match dependency {
            Dependency::Library(library_target_dependency) => {
                let target_name = self.with_project_and_target::<String, BeaverError>(library_target_dependency.target(&self).unwrap()/* should handle this properly */, |_, target| {
                    Ok(target.name().to_string())
                }).unwrap();
                f.write_fmt(format_args!("{}{}", prefix, target_name))?;
                if options.artifacts {
                    f.write_fmt(format_args!(" ({})", library_target_dependency.artifact(&self).unwrap()))?;
                }
                f.write_str(postfix)?;
            },
            Dependency::Flags { cflags, linker_flags, headers } => {
                use itertools::Itertools;

                f.write_fmt(format_args!("{}{{ cflags: {}, lflags: {}, headers: {} }}{}",
                    prefix,
                    cflags.as_ref().unwrap_or(&vec![]).join(", "),
                    linker_flags.as_ref().unwrap_or(&vec![]).join(", "),
                    headers.as_ref().map(|paths| paths.iter().map(|path| path.to_str().unwrap()).join(", ")).unwrap_or(String::from("")),
                    postfix
                ))?;
            },
            Dependency::CMakeId(id) => {
                let target_name = self.with_cmake_project_and_library(id, |_, target| {
                    Ok(target.unwrap().name().to_string())
                }).unwrap();
                f.write_fmt(format_args!("{}{}{}", prefix, target_name, postfix))?;
            },
            Dependency::Multi(items) => {
                for item in items {
                    self.print_fmt_dependency(f, item, options, prefix, postfix)?;
                }
            },
            Dependency::File(file) => {
                f.write_fmt(format_args!("{}{:?}{}", postfix, file, prefix))?;
            }
        }

        Ok(())
    }

    fn print_fmt_dependency_flags(&self, f: &mut std::fmt::Formatter<'_>, dependency: &Dependency, prefix: &str, postfix: &str) -> std::fmt::Result {
        let mut cflags = Vec::new();
        let mut additional_file_dependencies = Vec::new();
        dependency.public_cflags(self, &mut cflags, &mut additional_file_dependencies).unwrap();
        f.write_fmt(format_args!("{}CFlags: {}{}", prefix, cflags.join(" "), postfix))?;

        let mut linker_flags = Vec::new();
        dependency.linker_flags(self.target_triple(), self, &mut linker_flags, &mut additional_file_dependencies).unwrap();
        f.write_fmt(format_args!("{}Linker flags: {}{}", prefix, linker_flags.join(" "), postfix))?;

        Ok(())
    }
}

impl Beaver {
    // TODO: should this utilize print_?
    /// Used by the CLI
    pub fn fmt_debug(&self, str: &mut String) -> crate::Result<()> {
        let current_project_index = self.current_project_index();
        for (i, project) in self.projects()?.iter().enumerate() {
            if current_project_index == Some(i) {
                str.write_fmt(format_args!("{}\n", console::style(project.name()).blue())).map_err(|err| BeaverError::DebugBufferWriteError(err))?;
            } else {
                str.write_str(project.name()).map_err(|err| BeaverError::DebugBufferWriteError(err))?;
                str.write_char('\n').map_err(|err| BeaverError::DebugBufferWriteError(err))?;
            }

            for target in project.targets()?.iter() {
                use std::iter::Iterator;

                str.write_fmt(format_args!("  {} ({:?}) [{}]\n",
                    target.name(),
                    target.language(),
                    Iterator::intersperse(target.artifacts().iter().map(|art| match art {
                        ArtifactType::Library(lib) => lib.to_string(),
                        ArtifactType::Executable(exe) => exe.to_string(),
                    }), String::from(", "))
                        .fold(String::new(), |acc, val| {
                            let mut acc = acc;
                            acc.push_str(val.as_str());
                            acc
                        })
                )).map_err(|err| BeaverError::DebugBufferWriteError(err))?;
                for attr in target.debug_attributes() {
                    str.write_fmt(format_args!("    {}: {}\n", attr.0, attr.1)).map_err(|err| BeaverError::DebugBufferWriteError(err))?;
                }
                for dependency in target.dependencies()?.as_ref() {
                    if let Some(name) = dependency.ninja_name_not_escaped(self)? {
                        str.write_fmt(format_args!("    -> {}\n", name)).map_err(|err| BeaverError::DebugBufferWriteError(err))?;
                    } else {
                        str.write_fmt(format_args!("    -> {:?}\n", dependency)).map_err(|err| BeaverError::DebugBufferWriteError(err))?;
                    }
                }
            }
        }

        return Ok(());
    }
}

impl std::fmt::Display for Beaver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.print(f, PrintOptions::default())
    }
}

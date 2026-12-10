use std::fmt::Write;
use std::iter::repeat_n;

use itertools::Itertools;

use crate::Beaver;
use crate::project::Project;
use crate::target::{DependencyResolved, Target};

#[derive(Default)]
pub struct PrintOptions {
    pub informational_project: bool,
    pub informational_target: bool,
    pub targets: bool,
    pub target_type: bool,
    pub artifacts: bool,
    pub artifact_path: bool,
    pub dependencies: bool,
    pub dependencies_recursive: bool,
    pub target_language: bool,
}

const INDENT: &'static str = "  ";

impl Beaver {
    pub fn print(&self, f: &mut std::fmt::Formatter<'_>, options: PrintOptions) -> crate::Result<()> {
        let projects = self.projects();
        let curr_proj = self.get_current_project().map(|proj| Some(proj.id())).unwrap_or(None);
        for project in projects.iter() {
            if let Some(id) = curr_proj && project.id() == id && self.color_enabled() {
                f.write_fmt(format_args!("{}", console::style(project.name()).blue()))?;
            } else {
                f.write_str(project.name())?;
            }
            f.write_char('\n')?;

            if options.informational_project {
                f.write_fmt(format_args!("{}base dir: {}\n", INDENT, project.base_dir()))?;
                f.write_fmt(format_args!("{}build dir: {}\n", INDENT, project.build_dir()))?;
                if let Some(homepage) = project.homepage() {
                    f.write_fmt(format_args!("{}homepage: {}\n", INDENT, homepage))?;
                }
            }

            if options.targets {
                self.print_targets(f, project, &options)?;
            }
        }

        Ok(())
    }

    fn print_targets(&self, f: &mut std::fmt::Formatter<'_>, project: &Project, options: &PrintOptions) -> crate::Result<()> {
        for target in project.targets()?.iter() {
            f.write_fmt(format_args!("{INDENT}:{}", &target.name()))?;
            if let Some(language) = target.language() && options.target_language {
                f.write_fmt(format_args!(" ({language})"))?;
            }
            if options.target_type {
                f.write_str(if target.detail().is_lib() { " (lib)" } else { " (exe)" })?;
            }
            f.write_char('\n')?;

            if options.informational_target {
                let indent = repeat_n(INDENT, 2).join("");
                if let Some(description) = target.description() {
                    f.write_fmt(format_args!("{indent}description: {description}\n"))?;
                }
                if let Some(homepage) = target.homepage() {
                    f.write_fmt(format_args!("{indent}homepage: {homepage}\n"))?;
                }
                if let Some(version) = target.version() {
                    f.write_fmt(format_args!("{indent}version: {version:?}\n"))?;
                }
                if let Some(license) = target.license() {
                    f.write_fmt(format_args!("{indent}license: {}\n", license.join(", ")))?;
                }
            }

            if options.artifacts {
                for (artifact, path) in target.artifacts_and_paths() {
                    f.write_fmt(format_args!("{}{}{}", INDENT, INDENT, artifact.as_str()))?;
                    if options.artifact_path {
                        f.write_fmt(format_args!(": {}", path))?;
                    }
                    f.write_char('\n')?;
                }
            }

            if options.dependencies && !options.dependencies_recursive {
                let dependencies = target.direct_dependencies();
                if dependencies.len() > 0 {
                    f.write_fmt(format_args!("{}{}depends on:\n", INDENT, INDENT))?;
                    for dependency in dependencies {
                        f.write_fmt(format_args!("{}{}{}", INDENT, INDENT, INDENT))?;
                        dependency.resolved()?.fmt(self, f)?;
                        f.write_char('\n')?;
                    }
                }
            }

            if options.dependencies_recursive {
                if target.direct_dependencies().len() > 0 {
                    f.write_fmt(format_args!("{}{}depends on:\n", INDENT, INDENT))?;
                    let indent = repeat_n(INDENT, 3).join("");
                    self.write_dependencies(f, INDENT, &indent, target)?;
                }
            }
        }

        Ok(())
    }

    fn write_dependencies(&self, f: &mut std::fmt::Formatter<'_>, add_indent: &str, indent: &str, target: &Target) -> crate::Result<()> {
        let next_indent = String::from(indent) + add_indent;
        for dependency in target.direct_dependencies() {
            f.write_str(indent)?;
            let dep = dependency.resolved()?;
            dep.fmt(self, f)?;
            f.write_char('\n')?;
            match dep {
                DependencyResolved::Target(target, _) => self.write_dependencies(f, add_indent, &next_indent, target)?,
                _ => {}
            }
        }

        Ok(())
    }
}

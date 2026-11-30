use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt::{Formatter, Write};
use std::sync::Arc;

use bon::Builder;

// Builder //

#[derive(Builder)]
pub struct Command<'a> {
    #[builder(field)]
    short_cmds: HashMap<char, usize>,
    #[builder(field)]
    long_cmds: HashMap<&'a str, usize>,
    #[builder(field)]
    cmds: Vec<Arc<Command<'a>>>,
    #[builder(field)]
    default_cmd: Option<Arc<Command<'a>>>,

    #[builder(field)]
    short_args: HashMap<char, usize>,
    #[builder(field)]
    long_args: HashMap<&'a str, usize>,
    #[builder(field)]
    args: Vec<Arc<Arg<'a>>>,

    #[builder(field)]
    positional: Vec<Positional<'a>>,

    name: &'a str,
    long_name: Option<&'a str>,
    short_name: Option<char>,
    #[builder(default = false)]
    as_arg: bool,
    collect_dash: Option<&'a str>,
    #[builder(default = false)]
    default: bool,

    help: Option<&'a str>,

    #[builder(default = false)]
    hidden: bool
}

impl<'a, S: command_builder::State> CommandBuilder<'a, S> {
    pub fn subcommand(mut self, cmd: Command<'a>) -> Self {
        let i = self.cmds.len();
        if let Some(name) = cmd.long_name {
            self.long_cmds.insert(name, i);
        }
        if let Some(short) = cmd.short_name {
            self.short_cmds.insert(short, i);
        }
        let cmd = Arc::new(cmd);
        if cmd.default {
            self.default_cmd = Some(cmd.clone());
        }
        self.cmds.push(cmd);
        self
    }

    pub fn arg(mut self, arg: impl Into<Arc<Arg<'a>>>) -> Self {
        let arg = arg.into();
        let i = self.args.len();
        if let Some(name) = arg.long {
            self.long_args.insert(name, i);
        }
        if let Some(short) = arg.short {
            self.short_args.insert(short, i);
        }
        self.args.push(arg);
        self
    }

    pub fn args<A: Into<Arc<Arg<'a>>>>(mut self, args: impl IntoIterator<Item = A>) -> Self {
        for arg in args.into_iter() {
            self = self.arg(arg);
        }
        self
    }

    pub fn positional(mut self, positional: Positional<'a>) -> Self {
        self.positional.push(positional);
        self
    }
}

#[derive(Builder, Clone)]
pub struct Arg<'a> {
    name: &'a str,
    long: Option<&'a str>,
    short: Option<char>,
    help: Option<&'a str>,
    value: Option<&'a str>,
    #[builder(default = false)]
    value_optional: bool,
    #[builder(default = false)]
    hidden: bool,
    #[builder(default = false)]
    collect_count: bool
}

#[derive(Builder)]
pub struct Positional<'a> {
    name: &'a str,
    #[builder(default = false)]
    var_args: bool,
    #[builder(default = true)]
    required: bool,
    #[allow(unused)] // TODO
    help: Option<&'a str>
}

// Parse //

#[derive(Debug)]
pub enum PositionalMatch<'a> {
    Str(Cow<'a, str>),
    Vec(Vec<Cow<'a, str>>),
}

impl<'a> PositionalMatch<'a> {
    pub fn iter(&'a self) -> Box<dyn Iterator<Item = &'a str> + 'a> {
        match self {
            PositionalMatch::Str(str) => Box::new(std::iter::once(str.as_ref())),
            PositionalMatch::Vec(vals) => Box::new(vals.iter().map(|v| v.as_ref())),
        }
    }

    pub fn as_str(&'a self) -> &'a str {
        match self {
            PositionalMatch::Str(str) => str.as_ref(),
            PositionalMatch::Vec(_) => unreachable!(),
        }
    }
}

#[derive(Debug)]
pub enum ArgMatch<'a> {
    Count(u32),
    Value(Cow<'a, str>),
    Present
}

impl<'a> ArgMatch<'a> {
    pub fn as_count(&self) -> u32 {
        match self {
            ArgMatch::Count(i) => *i,
            _ => unreachable!()
        }
    }

    pub fn as_value(&'a self) -> &'a str {
        match self {
            ArgMatch::Value(val) => val.as_ref(),
            _ => unreachable!()
        }
    }
}

#[derive(Default, Debug)]
pub struct Matches<'a> {
    cmd: &'a str,
    args: HashMap<&'a str, ArgMatch<'a>>,
    positional: HashMap<&'a str, PositionalMatch<'a>>,
    submatch: Option<Box<Matches<'a>>>,
    after_dash: Vec<Cow<'a, str>>,
}

impl<'a> Matches<'a> {
    pub fn cmd(&self) -> &'a str {
        self.cmd
    }

    pub fn arg(&self, name: &str) -> Option<&ArgMatch<'a>> {
        self.args.get(name)
    }

    pub fn positional(&self, name: &str) -> Option<&PositionalMatch<'a>> {
        self.positional.get(name)
    }

    pub fn subcmd(&self) -> Option<&Box<Matches<'a>>> {
        self.submatch.as_ref()
    }

    pub fn match_subcmd(&self, name: &str) -> Option<&Matches<'a>> {
        let Some(submatch) = &self.submatch else {
            return None;
        };

        if submatch.cmd == name {
            Some(submatch)
        } else {
            None
        }
    }

    pub fn trailing(&self) -> &Vec<Cow<'a, str>> {
        &self.after_dash
    }
}

fn collect_arg<'a>(arg: &Arg<'a>, matches: &mut Matches<'a>, args: &mut dyn Iterator<Item = Cow<'a, str>>) -> Result<(), String> {
    if arg.collect_count {
        if !matches.args.contains_key(arg.name) {
            matches.args.insert(arg.name, ArgMatch::Count(0));
        }

        match matches.args.get_mut(arg.name).unwrap() {
            ArgMatch::Count(c) => *c += 1,
            ArgMatch::Value(_) |
            ArgMatch::Present => return Err(format!("Argument {} specified more than once", arg.name))
        }
    } else {
        matches.args.insert(arg.name, arg.from_args(args)?.map(ArgMatch::Value).unwrap_or(ArgMatch::Present));
    }

    Ok(())
}

impl<'a> Command<'a> {
    pub fn parse(&self, args: impl Iterator<Item = Cow<'a, str>>) -> Result<Matches<'a>, String> {
        self.from_args(&mut args.skip(1))
    }

    fn from_args(&self, args: &mut dyn Iterator<Item = Cow<'a, str>>) -> Result<Matches<'a>, String> {
        let mut matches = Matches {
            cmd: self.name,
            ..Matches::default()
        };
        let mut positional_index = 0;
        let mut is_after_double_dash = false;

        while let Some(arg) = args.next() {
            if is_after_double_dash {
                matches.after_dash.push(arg);
                continue;
            }

            if arg == "--" {
                if self.collect_dash.is_some() {
                    is_after_double_dash = true;
                    continue;
                }

                if self.parse_default(&mut matches, Some(arg), args)? {
                    break;
                }
                return Err("Unexpected `--`".to_string());
            }

            let delegated = if arg.starts_with("--") {
                self.parse_long_arg(arg, &mut matches, args)?
            } else if arg.starts_with('-') {
                self.parse_short_args(arg, &mut matches, args)?
            } else {
                self.parse_command_or_positional(arg, &mut matches, &mut positional_index, args)?
            };

            if delegated {
                break;
            }
        }

        if matches.submatch.is_none() {
            self.parse_default(&mut matches, None, args)?;
        }
        self.validate_positionals(positional_index)?;

        Ok(matches)
    }

    fn parse_long_arg(
        &self,
        arg: Cow<'a, str>,
        matches: &mut Matches<'a>,
        args: &mut dyn Iterator<Item = Cow<'a, str>>,
    ) -> Result<bool, String> {
        let name = arg.strip_prefix("--").unwrap();

        if let Some(argument) = self.long_args.get(name).map(|i| &self.args[*i]) {
            collect_arg(argument, matches, args)?;
            return Ok(false);
        }

        let subcommand = self.long_cmds.get(name)
            .map(|i| &self.cmds[*i])
            .filter(|cmd| cmd.as_arg)
            .or_else(|| self.cmds.iter().find(|cmd| cmd.as_arg && cmd.name == name));
        if let Some(cmd) = subcommand {
            collect_subcommand(cmd, matches, args)?;
            return Ok(true);
        }

        if self.parse_default(matches, Some(arg.clone()), args)? {
            return Ok(true);
        }

        Err(format!("Unknown argument {} for {}", name, self.name))
    }

    fn parse_short_args(
        &self,
        arg: Cow<'a, str>,
        matches: &mut Matches<'a>,
        args: &mut dyn Iterator<Item = Cow<'a, str>>,
    ) -> Result<bool, String> {
        let shorts = arg.strip_prefix('-').unwrap();
        if shorts.is_empty() {
            return Err("Unexpected argument '-'".to_string());
        }
        let shorts = shorts.to_string();

        for (index, short) in shorts.char_indices() {
            if let Some(argument) = self.short_args.get(&short).map(|i| &self.args[*i]) {
                collect_arg(argument, matches, args)?;
                continue;
            }

            if let Some(cmd) = self.short_cmds.get(&short).map(|i| &self.cmds[*i]).filter(|cmd| cmd.as_arg) {
                let suffix = &shorts[index + short.len_utf8()..];
                let suffix = (!suffix.is_empty()).then(|| Cow::Owned(format!("-{suffix}")));
                let mut subcommand_args = suffix.into_iter().chain(args);
                collect_subcommand(cmd, matches, &mut subcommand_args)?;
                return Ok(true);
            }

            let remaining = if index == 0 {
                arg.clone()
            } else {
                Cow::Owned(format!("-{}", &shorts[index..]))
            };
            if self.parse_default(matches, Some(remaining), args)? {
                return Ok(true);
            }

            return Err(format!("Unknown argument {} for {}", short, self.name));
        }

        Ok(false)
    }

    fn parse_command_or_positional(
        &self,
        arg: Cow<'a, str>,
        matches: &mut Matches<'a>,
        positional_index: &mut usize,
        args: &mut dyn Iterator<Item = Cow<'a, str>>,
    ) -> Result<bool, String> {
        if let Some(cmd) = self.long_cmds.get(arg.as_ref()).map(|i| &self.cmds[*i]) {
            collect_subcommand(cmd, matches, args)?;
            return Ok(true);
        }

        if arg.len() == 1 {
            let short = arg.chars().next().unwrap();
            if let Some(cmd) = self.short_cmds.get(&short).map(|i| &self.cmds[*i]) {
                collect_subcommand(cmd, matches, args)?;
                return Ok(true);
            }
        }

        if *positional_index < self.positional.len() {
            self.collect_positional(arg, matches, positional_index);
            return Ok(false);
        }

        if self.parse_default(matches, Some(arg.clone()), args)? {
            return Ok(true);
        }

        Err(format!("Unexpected positional argument {}", arg))
    }

    fn collect_positional(&self, arg: Cow<'a, str>, matches: &mut Matches<'a>, positional_index: &mut usize) {
        let positional = &self.positional[*positional_index];
        let (ty, val) = positional.from_arg(arg);

        match ty {
            PositionalResultType::Str => {
                matches.positional.insert(positional.name, PositionalMatch::Str(val));
                *positional_index += 1;
            },
            PositionalResultType::Vec => {
                let entry = matches.positional.entry(positional.name)
                    .or_insert_with(|| PositionalMatch::Vec(Vec::new()));
                match entry {
                    PositionalMatch::Str(_) => unreachable!(),
                    PositionalMatch::Vec(items) => items.push(val),
                }
            },
        }
    }

    fn parse_default(
        &self,
        matches: &mut Matches<'a>,
        arg: Option<Cow<'a, str>>,
        args: &mut dyn Iterator<Item = Cow<'a, str>>,
    ) -> Result<bool, String> {
        let Some(cmd) = &self.default_cmd else {
            return Ok(false);
        };

        let mut default_args = arg.into_iter().chain(args);
        collect_subcommand(cmd, matches, &mut default_args)?;
        Ok(true)
    }

    fn validate_positionals(&self, positional_index: usize) -> Result<(), String> {
        for positional in &self.positional[positional_index..] {
            if positional.required {
                return Err(format!("Missing required positional argument {}", positional.name));
            }
        }
        Ok(())
    }
}

fn collect_subcommand<'a>(
    cmd: &Command<'a>,
    matches: &mut Matches<'a>,
    args: &mut dyn Iterator<Item = Cow<'a, str>>,
) -> Result<(), String> {
    matches.submatch = Some(Box::new(cmd.from_args(args)?));
    Ok(())
}

impl<'a> Arg<'a> {
    fn from_args(&self, args: &mut dyn Iterator<Item = Cow<'a, str>>) -> Result<Option<Cow<'a, str>>, String> {
        if self.value.is_some() {
            // TODO: peek -> ignore arg
            if let Some(next_arg) = args.next() {
                Ok(Some(next_arg))
            } else {
                if !self.value_optional {
                    Err(format!("Missing value for argument {}", self.name))
                } else {
                    Ok(None)
                }
            }
        } else {
            Ok(None)
        }
    }
}

#[derive(PartialEq)]
enum PositionalResultType {
    Str,
    Vec,
}

impl<'a> Positional<'a> {
    fn from_arg(&self, arg: Cow<'a, str>) -> (PositionalResultType, Cow<'a, str>) {
        if self.var_args {
            (PositionalResultType::Vec, arg)
        } else {
            (PositionalResultType::Str, arg)
        }
    }
}

// Help //

pub struct CommandErrorUsageFormatter<'a>(&'a Command<'a>);

impl std::fmt::Display for CommandErrorUsageFormatter<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        self.0.print_help(f, false)
    }
}

pub struct CommandHelpFormatter<'a>(&'a Command<'a>, Option<&'a str>);

impl std::fmt::Display for CommandHelpFormatter<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        self.0.print_help_with_prefix(f, true, self.1)
    }
}

struct HelpString<'a> {
    usage: String,
    help: Option<&'a str>,
}

fn print_usages(usages: &[HelpString], f: &mut Formatter, w: i32, indent: &str, right_min_size: i32) -> std::fmt::Result {
    let mut on_same_line = true;
    let right_start = usages.iter()
        .map(|v| (v.usage.len() as i32) + (indent.len() as i32))
        .filter(|len| *len < (w as i32 / 2) && (w as i32) - *len > right_min_size)
        .max()
        .map(|v| v + 1 /* space */)
        .unwrap_or_else(|| {
            on_same_line = false;
            (indent.len() * 2) as i32
        });
    let right_len = (w as i32) - right_start;

    let mut curr_pos = 0;

    for usage in usages {
        f.write_str(indent)?;
        f.write_str(&usage.usage)?;
        curr_pos += (indent.len() + usage.usage.len()) as i32;

        if let Some(help) = usage.help {
            let wrapped = textwrap::wrap(help, right_len as usize);

            for line in wrapped {
                if curr_pos > 0 && (!on_same_line || curr_pos > right_start) {
                    f.write_char('\n')?;
                    curr_pos = 0;
                }

                for _ in curr_pos..right_start {
                    f.write_char(' ')?;
                }

                f.write_str(&line)?;
                f.write_char('\n')?;
                curr_pos = 0;
            }
        }

        curr_pos = 0;
    }

    Ok(())
}

impl<'a> Command<'a> {
    pub fn fmt_err(&'a self) -> CommandErrorUsageFormatter<'a> {
        CommandErrorUsageFormatter(self)
    }

    pub fn fmt_help(&'a self) -> CommandHelpFormatter<'a> {
        CommandHelpFormatter(self, None)
    }

    pub fn fmt_subcommand_help(&'a self, name: &str) -> Option<CommandHelpFormatter<'a>> {
        self.cmds.iter()
            .find(|cmd| cmd.name == name)
            .map(|cmd| CommandHelpFormatter(cmd, Some(self.name)))
    }

    pub fn print_help(&self, f: &mut Formatter, include_prog_info: bool) -> std::fmt::Result {
        self.print_help_with_prefix(f, include_prog_info, None)
    }

    fn print_help_with_prefix(&self, f: &mut Formatter, include_prog_info: bool, prefix: Option<&str>) -> std::fmt::Result {
        let right_min_size = 10_i32;
        let indent = "  ";

        let stdout = console::Term::stdout();
        let (_, w) = stdout.size();

        let help = self.help_string(true);
        if include_prog_info {
            if let Some(help) = help.help {
                f.write_str(help)?;
                f.write_str("\n\n")?;
            }
        }

        let usage = if let Some(prefix) = prefix {
            format!("{} {}", prefix, help.usage)
        } else if self.long_name.is_none() {
            format!("{} {}", self.name, help.usage)
        } else {
            help.usage
        };
        let subcommand = if self.cmds.is_empty() { "" } else { " [SUBCOMMAND]" };
        f.write_fmt(format_args!("{}: {}{}\n", console::style("Usage").bold().underlined(), usage.trim_end(), subcommand))?;

        self.print_cmds(f, w as i32, indent, right_min_size)?;
        self.print_args(f, w as i32, indent, right_min_size)?;

        Ok(())
    }

    fn print_cmds(&self, f: &mut Formatter, w: i32, indent: &str, right_min_size: i32) -> std::fmt::Result {
        if self.cmds.len() > 0 {
            let mut cmd_usages = Vec::new();
            f.write_fmt(format_args!("\n{}:\n", console::style("Commands").bold().underlined()))?;

            for cmd in &self.cmds {
                if cmd.hidden { continue; }
                cmd_usages.push(cmd.help_string(false));
            }

            print_usages(&cmd_usages, f, w, indent, right_min_size)?;
        }

        Ok(())
    }

    fn print_args(&self, f: &mut std::fmt::Formatter, w: i32, indent: &str, right_min_size: i32) -> std::fmt::Result {
        if self.args.len() > 0 {
            let mut arg_usages = Vec::new();
            f.write_fmt(format_args!("\n{}:\n", console::style("Options").bold().underlined()))?;

            for arg in &self.args {
                if arg.hidden { continue; }
                arg_usages.push(arg.help_string());
            }

            print_usages(&arg_usages, f, w, indent, right_min_size)?;
        }

        Ok(())
    }

    fn help_string(&self, include_args: bool) -> HelpString<'a> {
        let mut left = String::new();

        if let Some(name) = self.long_name {
            if self.as_arg {
                left += "--";
            }
            left += name;
            left.push(' ');
        }

        if !include_args || self.long_name.is_none() {
            if let Some(short) = self.short_name {
                if self.as_arg {
                    left.push('-');
                }
                left.push(short);
                if include_args {
                    left.push(' ');
                }
            }
        }

        if include_args {
            if !self.args.is_empty() {
                left += "[OPT...] ";
            }

            for pos in self.positional.iter() {
                if pos.required {
                    left.push('<')
                } else {
                    left.push('[');
                }

                left += pos.name;
                if pos.var_args {
                    left += "...";
                }

                if pos.required {
                    left.push('>')
                } else {
                    left.push(']');
                }

                left.push(' ');
            }

            if let Some(dash) = self.collect_dash {
                left += "-- [";
                left += dash;
                left += "...]";
            }
        }

        return HelpString { usage: left, help: self.help };
    }
}

impl<'a> Arg<'a> {
    fn help_string(&self) -> HelpString<'a> {
        let mut left = String::new();

        if let Some(name) = self.long {
            left += "--";
            left += name;
            left.push(' ');
        }

        if let Some(short) = self.short {
            left.push('-');
            left.push(short);
            left.push(' ');
        }

        if let Some(val) = self.value {
            if self.value_optional {
                left.push('[');
            } else {
                left.push('<');
            }

            left += val;

            if self.value_optional {
                left.push(']');
            } else {
                left.push('>');
            }
        }

        HelpString { usage: left, help: self.help }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse<'a>(
        command: &Command<'a>,
        args: impl IntoIterator<Item = &'a str>,
    ) -> Result<Matches<'a>, String> {
        command.parse(args.into_iter().map(Cow::Borrowed))
    }

    fn positional_values(matches: &Matches<'_>, name: &str) -> Vec<String> {
        match matches.positional(name).unwrap() {
            PositionalMatch::Vec(values) => values.iter().map(|value| value.to_string()).collect(),
            PositionalMatch::Str(_) => panic!("expected a variadic positional argument"),
        }
    }

    #[test]
    fn parses_as_arg_subcommand_with_positional_arguments() {
        let command = Command::builder()
            .name("prog")
            .subcommand(Command::builder()
                .name("run")
                .as_arg(true)
                .positional(Positional::builder()
                    .name("ARGS")
                    .var_args(true)
                    .required(false)
                    .build())
                .build())
            .subcommand(Command::builder()
                .name("default")
                .default(true)
                .build())
            .build();

        let matches = parse(&command, ["prog", "--run", "arg1", "arg2"]).unwrap();
        let run = matches.match_subcmd("run").unwrap();
        assert_eq!(positional_values(run, "ARGS"), ["arg1", "arg2"]);
    }

    #[test]
    fn parses_all_arguments_with_default_subcommand() {
        let command = Command::builder()
            .name("prog")
            .subcommand(Command::builder()
                .name("default")
                .default(true)
                .positional(Positional::builder()
                    .name("ARGS")
                    .var_args(true)
                    .required(false)
                    .build())
                .build())
            .build();

        let matches = parse(&command, ["prog", "arg1", "arg2"]).unwrap();
        let default = matches.match_subcmd("default").unwrap();
        assert_eq!(positional_values(default, "ARGS"), ["arg1", "arg2"]);
    }

    #[test]
    fn selects_default_subcommand_without_arguments() {
        let command = Command::builder()
            .name("prog")
            .subcommand(Command::builder()
                .name("default")
                .default(true)
                .build())
            .build();

        let matches = parse(&command, ["prog"]).unwrap();
        assert!(matches.match_subcmd("default").is_some());
    }

    #[test]
    fn preserves_arguments_forwarded_to_default_subcommand() {
        let command = Command::builder()
            .name("prog")
            .subcommand(Command::builder()
                .name("default")
                .default(true)
                .arg(Arg::builder()
                    .name("verbose")
                    .long("verbose")
                    .build())
                .positional(Positional::builder()
                    .name("ARGS")
                    .var_args(true)
                    .required(false)
                    .build())
                .build())
            .build();

        let matches = parse(&command, ["prog", "--verbose", "arg1"]).unwrap();
        let default = matches.match_subcmd("default").unwrap();
        assert!(matches!(default.arg("verbose"), Some(ArgMatch::Present)));
        assert_eq!(positional_values(default, "ARGS"), ["arg1"]);
    }

    #[test]
    fn forwards_double_dash_to_default_subcommand() {
        let command = Command::builder()
            .name("prog")
            .subcommand(Command::builder()
                .name("default")
                .default(true)
                .collect_dash("ARGS")
                .build())
            .build();

        let matches = parse(&command, ["prog", "--", "arg1", "arg2"]).unwrap();
        let default = matches.match_subcmd("default").unwrap();
        assert_eq!(default.after_dash, [Cow::Borrowed("arg1"), Cow::Borrowed("arg2")]);
    }

    #[test]
    fn formats_option_values_and_variadic_usage() {
        let command = Command::builder()
            .name("build")
            .long_name("build")
            .short_name('b')
            .as_arg(true)
            .arg(Arg::builder()
                .name("opt")
                .long("opt")
                .short('o')
                .value("OPT")
                .value_optional(true)
                .build())
            .arg(Arg::builder()
                .name("target")
                .long("target")
                .short('t')
                .value("TARGET")
                .build())
            .positional(Positional::builder()
                .name("TARGETS")
                .var_args(true)
                .required(false)
                .build())
            .collect_dash("SCRIPT-ARGS")
            .build();

        assert_eq!(command.help_string(true).usage, "--build [OPT...] [TARGETS...] -- [SCRIPT-ARGS...]");
        assert_eq!(command.help_string(false).usage, "--build -b");
        assert_eq!(command.args[0].help_string().usage.trim_end(), "--opt -o [OPT]");
        assert_eq!(command.args[1].help_string().usage.trim_end(), "--target -t <TARGET>");

        let short_only = Command::builder()
            .name("help")
            .short_name('h')
            .as_arg(true)
            .positional(Positional::builder()
                .name("SUBCOMMAND")
                .required(false)
                .build())
            .build();
        assert_eq!(short_only.help_string(true).usage, "-h [SUBCOMMAND] ");
    }
}

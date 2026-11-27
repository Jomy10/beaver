use std::borrow::Cow;
use std::collections::HashMap;
use std::io::Write;
use std::{fs, io};
use std::path::Path;

use boar::{Boa, BoaVec, BoasStr};

use crate::BeaverError;

#[derive(Default, Debug)]
pub struct Writer<'a> {
    vars: Vec<(BoasStr<'a>, BoasStr<'a>)>,
    rules: HashMap<BoasStr<'a>, Rule<'a>>,
    builds: Vec<BuildStmt<'a>>,
    pools: Vec<Pool<'a>>,
    defaults: Vec<BoasStr<'a>>,
}

#[derive(Default, Debug)]
pub struct Fragment<'a> {
    // vars: Vec<(Cow<'static, str>, Cow<'static, str>)>,
    pub rules: Vec<Boa<'a, Rule<'a>>>,
    pub builds: Vec<BuildStmt<'a>>,
}

#[derive(Default, Clone, Debug)]
pub struct Rule<'a> {
    pub name: BoasStr<'a>,
    pub command: BoasStr<'a>,
    pub description: Option<BoasStr<'a>>,
    pub deps: Option<BoasStr<'a>>,
    pub depfile: Option<BoasStr<'a>>,
    pub pool: Option<BoasStr<'a>>,
}

#[derive(Default, Debug)]
pub struct BuildStmt<'a> {
    pub outputs: Cow<'a, [BoasStr<'a>]>,
    pub implicit_outputs: &'a [BoasStr<'a>],
    pub rule: BoasStr<'a>,
    pub inputs: BoaVec<'a, BoasStr<'a>>,
    /// `| a b`
    pub implicit: BoaVec<'a, BoasStr<'a>>,
    /// `|| a b`
    pub order_only: &'a [BoasStr<'a>],
    pub vars: BoaVec<'a, (BoasStr<'a>, BoasStr<'a>)>,
}

#[derive(Default, Debug)]
pub struct Pool<'a> {
    pub name: BoasStr<'a>,
    pub depth: u32
}

impl<'a> BuildStmt<'a> {
    pub fn phony(name: BoasStr<'a>, other_rules: BoaVec<'a, BoasStr<'a>>) -> BuildStmt<'a> {
        BuildStmt {
            rule: "phony".into(),
            inputs: other_rules,
            outputs: Cow::Owned(vec![name]),
            ..Default::default()
        }
    }
}

impl<'a> Fragment<'a> {
    pub fn add_rule(&mut self, rule: impl Into<Boa<'a, Rule<'a>>>) {
        self.rules.push(rule.into());
    }

    pub fn add_build(&mut self, stmt: BuildStmt<'a>) {
        self.builds.push(stmt);
    }
}

impl<'a> Writer<'a> {
    #[allow(unused)]
    pub fn add_rule(&mut self, rule: Rule<'a>) {
        self.rules.insert(rule.name.clone(), rule);
    }

    #[allow(unused)]
    pub fn add_build(&mut self, stmt: BuildStmt<'a>) {
        self.builds.push(stmt);
    }

    pub fn add_pool(&mut self, pool: Pool<'a>) {
        self.pools.push(pool);
    }

    #[allow(unused)]
    pub fn add_var(&mut self, name: BoasStr<'a>, value: BoasStr<'a>) {
        self.vars.push((name, value));
    }

    pub fn merge(&mut self, mut frag: Fragment<'a>) {
        for rule in frag.rules.drain(..) {
            if !self.rules.contains_key(&rule.name) {
                self.rules.insert(rule.name.clone(), rule.into_owned());
            }
        }
        self.builds.extend(frag.builds);
    }

    pub fn write(&self, path: impl AsRef<Path>) -> Result<(), BeaverError> {
        let path = path.as_ref();
        if let Some(dir) = path.parent() && !std::fs::exists(dir).unwrap_or(false) {
            std::fs::create_dir_all(dir).map_err(|err| BeaverError::io(err, "while creating build directory for build.ninja"))?;
        }

        let f = fs::OpenOptions::new()
            .create(true)
            .write(true)
            .open(path)
            .map_err(|err| BeaverError::io(err, "while opening ninja.build"))?;
        let mut writer = io::BufWriter::new(f);

        self.write_file(&mut writer)
            .map_err(|err| BeaverError::io(err, "while writing to ninja.build"))?;

        writer.flush().map_err(|err| BeaverError::io(err, "while flushing ninja.build"))?;

        Ok(())
    }

    fn write_file(&self, writer: &mut io::BufWriter<fs::File>) -> Result<(), io::Error> {
        writer.write("ninja_required_version = 1.10\n\n".as_bytes())?;

        for (name, value) in &self.vars {
            writer.write(name.as_bytes())?;
            writer.write(b" = ")?;
            writer.write(value.as_bytes())?;
            writer.write(b"\n")?;
        }

        for pool in &self.pools {
            writer.write(b"pool ")?;
            writer.write(pool.name.as_bytes())?;
            writer.write(b"\n  depth = ")?;
            writer.write(pool.depth.to_string().as_bytes())?;
            writer.write(b"\n")?;
        }

        for (_, rule) in &self.rules {
            writer.write(b"rule ")?;
            writer.write(rule.name.as_bytes())?;
            writer.write(b" \n  command = ")?;
            writer.write(rule.command.as_bytes())?;
            writer.write(b"\n")?;

            if let Some(desc) = &rule.description {
                writer.write(b"  description = ")?;
                writer.write(desc.as_bytes())?;
                writer.write(b"\n")?;
            }

            if let Some(deps) = &rule.deps {
                writer.write(b"  deps = ")?;
                writer.write(deps.as_bytes())?;
                writer.write(b"\n")?;
            }

            if let Some(depfile) = &rule.depfile {
                writer.write(b"  depfile = ")?;
                writer.write(depfile.as_bytes())?;
                writer.write(b"\n")?;
            }

            if let Some(pool) = &rule.pool {
                writer.write("  pool = ".as_bytes())?;
                writer.write(pool.as_bytes())?;
                writer.write("\n".as_bytes())?;
            }

            writer.write("\n".as_bytes())?;
        }

        for b in &self.builds {
            // build [outputs] | [implicit_outputs]: rule [inputs] | [implicit] || [order_only]
            writer.write(b"build")?;
            Self::write_paths(&b.outputs, writer)?;
            if b.implicit_outputs.len() > 0 {
                writer.write(b" |")?;
                Self::write_paths(&b.implicit_outputs, writer)?;
            }
            writer.write(b": ")?;
            writer.write(b.rule.as_bytes())?;
            Self::write_paths(&b.inputs, writer)?;
            if b.implicit.len() > 0 {
                writer.write(b" |")?;
                Self::write_paths(&b.implicit, writer)?;
            }
            if b.order_only.len() > 0 {
                writer.write(b" ||")?;
                Self::write_paths(&b.order_only, writer)?;
            }
            writer.write(b"\n")?;

            for (k, v) in b.vars.iter() {
                writer.write(b"  ")?;
                writer.write(k.as_bytes())?;
                writer.write(b" = ")?;
                writer.write(v.as_bytes())?;
                writer.write(b"\n")?;
            }
        }

        if !self.defaults.is_empty() {
            writer.write(b"\ndefault")?;
            Self::write_paths(&self.defaults, writer)?;
            writer.write(b"\n")?;
        }

        Ok(())
    }

    fn write_paths<'f, S: AsRef<str> + 'f>(paths: &[S], writer: &mut io::BufWriter<fs::File>) -> Result<(), io::Error> {
        for p in paths {
            writer.write(b" ")?;
            writer.write(escape_path(p.as_ref()).as_bytes())?;
        }

        Ok(())
    }
}

// See: https://github.com/ninja-build/ninja/blob/master/misc/ninja_syntax.py#L29
pub(crate) fn escape_path(s: &str) -> String {
    assert!(!s.contains('\n'), "newline in ninja path: {s:?}");
    let mut char_indices = s.char_indices();
    if char_indices.next().map(|(_, c)| c) == Some('$')
        && char_indices.next().map(|(_, c)|
            c.is_alphanumeric()
                || c == '_'
                || c == '{'
        ).unwrap_or(false)
    {
        s.replace(' ', "$ ")
            .replace(':', "$:")
    } else {
        s.replace('$', "$$")
            .replace(' ', "$ ")
            .replace(':', "$:")
    }
}

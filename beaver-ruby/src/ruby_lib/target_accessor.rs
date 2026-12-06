use std::borrow::Cow;
use std::str::FromStr;
use std::sync::Arc;
use std::thread::JoinHandle;

use beaver::target::params::{LibraryArtifactType, TArtifactType};
use beaver::target::{DependencyData, Target};
use camino::{Utf8Path, Utf8PathBuf};
use magnus::Module;
use magnus::value::ReprValue;

use crate::ext::StringOrSymbol;
use crate::ruby_lib::dependency::DependencyAccessor;
use crate::{BeaverRubyError, ext, get_ctx};

// /// Split on the value where `predicate` is false
// fn split_iter<Iter: Iterator>(iter: Iter, predicate: impl Fn(&Iter::Item) -> bool) -> (std::vec::IntoIter<Iter::Item>, std::iter::Peekable<Iter>) {
//     let mut first_part = Vec::new();
//     let mut iter = iter.peekable();
//     while let Some(n) = iter.peek() {
//         if predicate(n) {
//             first_part.push(iter.next().unwrap());
//         } else {
//             break;
//         }
//     }
//
//     return (first_part.into_iter(), iter);
// }

#[magnus::wrap(class = "TargetAccessor")]
pub struct TargetAccessor(pub Arc<Target>);

impl TargetAccessor {
    fn run(&self, args: &[magnus::Value]) -> Result<(), magnus::Error> {
        let ruby = unsafe { magnus::Ruby::get_unchecked() };
        let ctx = get_ctx();

        let args = args.iter()
            .map(|arg| StringOrSymbol::try_from(*arg))
            .collect::<Result<Vec<StringOrSymbol>, BeaverRubyError>>()?;
        let args = args.iter().map(|v| v.as_cow()).collect::<Result<Vec<Cow<'_, str>>, BeaverRubyError>>()?;

        let script_dir: magnus::RString = ruby.module_kernel().funcall("__dir__", ())?;
        let script_dir = Utf8Path::new(unsafe { script_dir.as_str()? });

        ctx.beaver().map_err(BeaverRubyError::from)?
            .run_at(self.0.clone(), script_dir, args.iter().map(|v| v.as_ref()))
            .map_err(BeaverRubyError::from)
            .map_err(Into::into)
    }

    /// Run the process on a separate thread
    fn run_thread(&self, args: &[magnus::Value]) -> Result<magnus::Thread, magnus::Error> {
        let args = args.iter()
            .map(|arg| StringOrSymbol::try_from(*arg).map(|v| v.to_string()))
            .collect::<Result<Vec<String>, BeaverRubyError>>()?;

        let ruby = unsafe { magnus::Ruby::get_unchecked() };
        let ctx = get_ctx();
        let bvr = ctx.beaver().map_err(BeaverRubyError::from)?;
        let target = self.0.clone();
        let script_dir: magnus::RString = ruby.module_kernel().funcall("__dir__", ())?;
        let script_dir = Utf8PathBuf::from_str(unsafe { script_dir.as_str()? }).unwrap();
        let handle: JoinHandle<Result<(), BeaverRubyError>> = std::thread::spawn(move || {
            bvr.run_at(target, &script_dir, args.into_iter())
                .map_err(BeaverRubyError::from)
        });

        let thr = ruby.thread_create_from_fn(|ruby| {
            loop {
                if handle.is_finished() {
                    let v = match handle.join() {
                        Ok(v) => v.map_err(|err| err.into()),
                        Err(err) => Err(BeaverRubyError::panic(err)),
                    }?;
                    return Ok(v);
                } else {
                    ruby.thread_sleep(std::time::Duration::from_millis(10))?;
                }
            }
        });

        thr.run()?;

        return Ok(thr);
    }

    fn build(&self) -> Result<(), magnus::Error> {
        let context = get_ctx();

        context.beaver().map_err(BeaverRubyError::from)?
            .build(&[self.0.clone()])
            .map_err(|err| BeaverRubyError::from(err).into())
    }

//     /// Set the name of the pkgconfig file, or the path to the pkgconfig file for a Meson target
//     fn set_pkgconfig(&self, name: String) -> Result<(), magnus::Error> {
//         let context = &CTX.get().unwrap().context();
//
//         context.with_project_and_target_mut::<(), BeaverRubyError>(&TargetRef { target: self.id, project: self.projid }, |project, target| {
//             let path = if name.ends_with(".pc") {
//                 PathBuf::from(name)
//             } else {
//                 project.build_dir().join("meson-uninstalled").join(name + "-uninstalled.pc")
//             };
//
//             match target {
//                 beaver::traits::AnyTarget::Library(any_library) => match any_library {
//                     beaver::traits::AnyLibrary::Meson(library) => {
//                         library.set_pkg_config_path(path).map_err(|err| err.into())
//                     },
//                     _ => Err(BeaverRubyError::SetPkgconfigOnNonMesonTarget)
//                 },
//                 beaver::traits::AnyTarget::Executable(_) => Err(BeaverRubyError::SetPkgconfigOnNonMesonTarget),
//             }
//         }).map_err(|err| err.into())
//     }

//     fn add_dependency(&self, dependency: magnus::Value) -> Result<(), magnus::Error> {
//         let context = &CTX.get().unwrap().context();
//
//         let dep = Dependency::try_from_value(dependency, context)?;
//
//         context.with_project_and_target_mut::<(), BeaverError>(&TargetRef { target: self.id, project: self.projid }, |_, target| {
//             target.add_dependency(dep)
//         }).map_err(|err| BeaverRubyError::from(err).into())
//     }
//
    fn artifacts(&self) -> magnus::RHash {
        let ruby = unsafe { magnus::Ruby::get_unchecked() };

        ruby.hash_from_iter(self.0.artifacts_and_paths()
            .map(|(artifact, path)| (
                ruby.to_symbol(artifact.as_str()),
                ruby.str_new(path.as_str())
            ))
        )
    }

    fn as_dep(&self, artifact_type: magnus::Value) -> Result<DependencyAccessor, magnus::Error> {
        let artifact = ext::StringOrSymbol::try_from(artifact_type)?;
        let artifact = LibraryArtifactType::parse(&artifact.as_cow()?).map_err(BeaverRubyError::from)?;

        let dep = DependencyData::new_target(self.0.clone(), artifact);

        return Ok(DependencyAccessor(dep));
    }

    fn name(&self) -> magnus::RString {
        let ruby = unsafe { magnus::Ruby::get_unchecked() };
        ruby.str_new(self.0.name().as_ref())
        // let context = &CTX.get().unwrap().context();
        // context.with_project_and_target::<magnus::RString, BeaverError>(&TargetRef { target: self.id, project: self.projid }, |_, target| {
        //     Ok(ruby.str_new(target.name()))
        // }).map_err(|err| BeaverRubyError::from(err).into())
    }
}

pub fn register(ruby: &magnus::Ruby) -> Result<(), magnus::Error> {
    let class = ruby.define_class("TargetAccessor", ruby.class_object())?;
    class.define_method("run", magnus::method!(TargetAccessor::run, -1))?;
    class.define_method("build", magnus::method!(TargetAccessor::build, 0))?;
    // class.define_method("set_pkgconfig", magnus::method!(TargetAccessor::set_pkgconfig, 1))?;
    class.define_method("run_thread", magnus::method!(TargetAccessor::run_thread, -1))?;
    // class.define_method("add_dependency", magnus::method!(TargetAccessor::add_dependency, 1))?;
    class.define_method("artifacts", magnus::method!(TargetAccessor::artifacts, 0))?;
    class.define_method("dep", magnus::method!(TargetAccessor::as_dep, 1))?;
    class.define_method("name", magnus::method!(TargetAccessor::name, 0))?;

    return Ok(());
}

use std::sync::Arc;

use beaver::project::Project;

use magnus::Module;
use magnus::value::ReprValue;

use crate::{BeaverRubyError, ext, get_ctx};

use super::target_accessor::TargetAccessor;

#[derive(Debug, Clone)]
#[magnus::wrap(class = "ProjectAccessor")]
pub struct ProjectAccessor(pub Arc<Project>);

impl ProjectAccessor {
    fn access(name: String) -> Result<ProjectAccessor, magnus::Error> {
        let ctx = get_ctx();
        let bvr = ctx.beaver().map_err(BeaverRubyError::from)?;
        let proj = bvr.get_project_by_name(&name).map_err(BeaverRubyError::from)?;
        Ok(ProjectAccessor(proj))
    }

    fn access_current() -> Result<ProjectAccessor, magnus::Error> {
        let ctx = get_ctx();
        let bvr = ctx.beaver().map_err(BeaverRubyError::from)?;
        let curr_proj = bvr.get_current_project().map_err(BeaverRubyError::from)?;
        Ok(ProjectAccessor(curr_proj))
    }

    fn target(&self, name: String) -> Result<TargetAccessor, magnus::Error> {
        let target = self.0.get_target_by_name(&name).map_err(BeaverRubyError::from)?;
        Ok(TargetAccessor(target))
    }

    fn build_dir(&self) -> magnus::RString {
        let ruby = unsafe { magnus::Ruby::get_unchecked() };
        ruby.str_new(self.0.build_dir().as_str())
    }

    fn base_dir(&self) -> magnus::RString {
        let ruby = unsafe { magnus::Ruby::get_unchecked() };
        ruby.str_new(self.0.base_dir().as_str())
    }

    fn name(&self) -> magnus::RString {
        let ruby = unsafe { magnus::Ruby::get_unchecked() };
        ruby.str_new(&self.0.name())
    }

    fn add_cflags(&self, args: &[magnus::Value]) -> Result<ProjectAccessor, magnus::Error> {
        let proj = self.0.try_as_mutable().map_err(BeaverRubyError::from)?;

        for arg in args.into_iter()
            .map(|arg| arg.to_r_string())
        {
            proj.add_cflag(arg?.to_string()?);
        }

        Ok(self.clone())
    }

    fn add_linker_flags(&self, args: &[magnus::Value]) -> Result<ProjectAccessor, magnus::Error> {
        let proj = self.0.try_as_mutable().map_err(BeaverRubyError::from)?;

        for arg in args.into_iter()
            .map(|arg| arg.to_r_string())
        {
            proj.add_linker_flag(arg?.to_string()?);
        }

        Ok(self.clone())
    }
}

pub fn register(ruby: &magnus::Ruby) -> Result<(), BeaverRubyError> {
    let class = ruby.define_class("ProjectAccessor", ruby.class_object())?;
    class.define_method("target", magnus::method!(ProjectAccessor::target, 1))?;
    class.define_method("build_dir", magnus::method!(ProjectAccessor::build_dir, 0))?;
    class.define_method("base_dir", magnus::method!(ProjectAccessor::base_dir, 0))?;
    class.define_method("name", magnus::method!(ProjectAccessor::name, 0))?;
    class.define_method("add_cflags", magnus::method!(ProjectAccessor::add_cflags, -1))?;
    class.define_method("add_linker_flags", magnus::method!(ProjectAccessor::add_linker_flags, -1))?;
    class.define_method("add_lflags", magnus::method!(ProjectAccessor::add_linker_flags, -1))?;

    ruby.define_global_function("project", magnus::function!(ProjectAccessor::access, 1))?;
    ruby.define_global_function("current_project", magnus::function!(ProjectAccessor::access_current, 0))?;

    Ok(())
}

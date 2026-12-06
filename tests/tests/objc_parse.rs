use std::error::Error;
use std::sync::Arc;

use beaver::target::Target;
use beaver::target::flag_writer::VecFlagWriter;
use beaver::target::params::Language;
use integration_tests::{AssertIn, check_ok, default_beaver, expect_struct, expect_target, init_log};

#[test]
fn parse_objc() -> Result<(), Box<dyn Error>> {
    init_log();

    let (bvr, rb, base_dir) = default_beaver("../examples/objc/beaver.rb")?;

    let proj = bvr.get_project_by_name("Obj-C_Project");
    let proj = check_ok!(proj);

    expect_struct!(proj,
        name() => "Obj-C_Project",
        build_dir() in &base_dir.path().join("build"),
        base_dir() => std::path::absolute("../examples/objc")?.canonicalize()?,
        targets().unwrap().len() => 1
    );

    let target: Arc<Target> = expect_target!(proj, "hello_objc",
        language() => Some(Language::OBJC),
        direct_dependencies().len() => 1,
        // objc_arc => true
    );

    let framework = &target.direct_dependencies()[0];
    let framework = framework.resolved()?;
    let mut cflags = VecFlagWriter::new();
    let mut linker_flags = VecFlagWriter::new();
    let mut artifact_implicit_dependencies = Vec::new();
    let mut object_implicit_dependencies = Vec::new();
    let mut artifact_input_files = Vec::new();
    let mut min_cstd = None;
    let mut min_cxxstd = None;
    let mut language = None;
    framework.link_against_flags(&mut cflags, &mut linker_flags, &mut artifact_implicit_dependencies, &mut object_implicit_dependencies, &mut artifact_input_files, &mut min_cstd, &mut min_cxxstd, &mut language)?;

    assert_eq!(linker_flags.as_slice(), &["-framework", "Foundation"]);

    unsafe { beaver_frontend::close(bvr, rb)?; }

    Ok(())
}

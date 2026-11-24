use std::error::Error;
use std::sync::Arc;

use beaver::target::Target;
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
        build_dir() in &base_dir.join("build"),
        base_dir() => std::path::absolute("../examples/objc")?.canonicalize()?,
        targets().len() => 1
    );

    let target: Arc<Target> = expect_target!(proj, "hello_objc",
        language() => Some(Language::OBJC),
        direct_dependencies().len() => 1,
        // objc_arc => true
    );

    let _framework = &target.direct_dependencies()[0];

    unsafe { beaver_frontend::close(bvr, rb)?; }

    Ok(())
}

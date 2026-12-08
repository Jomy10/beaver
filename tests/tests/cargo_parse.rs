use std::error::Error;

use beaver::target::params::{ArtifactType, Language, LibraryArtifactType, Version};
use integration_tests::{check_ok, default_beaver, expect_struct, expect_target, init_log};

#[test]
fn parse() -> Result<(), Box<dyn Error>> {
    init_log();

    let (bvr, rb, _base_dir) = default_beaver("../examples/cargo/beaver.rb")?;

    let proj = bvr.get_project_by_name("TestCargo");
    let proj = check_ok!(proj);

    expect_struct!(proj,
        targets().unwrap().len() => 1
    );

    expect_target!(proj, "TestCargo",
        direct_dependencies().len() => 1,
        language() => Some(Language::C),
        detail().is_exe() => true,
        projid() => proj.id()
    );

    bvr.finalize()?;

    let cargo_proj = bvr.get_project_by_name("hello-world");
    let cargo_proj = check_ok!(cargo_proj);

    expect_struct!(cargo_proj,
        targets().unwrap().len() => 1
    );

    expect_target!(cargo_proj, "hello_world",
        projid() => cargo_proj.id(),
        version() => Some(&Version::Semver(semver::Version::new(0, 1, 0))),
        detail().is_lib() => true,
        artifacts().next() => Some(ArtifactType::Library(LibraryArtifactType::Staticlib))
    );

    unsafe { beaver_frontend::close(bvr, rb)? }

    Ok(())
}

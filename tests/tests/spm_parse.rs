use std::error::Error;

use beaver::target::params::{ArtifactType, Language, LibraryArtifactType};
use integration_tests::{check_ok, default_beaver, expect_struct, expect_target, init_log};

#[test]
fn parse() -> Result<(), Box<dyn Error>> {
    init_log();

    let (bvr, rb, _base_dir) = default_beaver("../examples/spm/beaver.rb")?;

    let proj = bvr.get_project_by_name("TestSwift");
    let proj = check_ok!(proj);

    expect_struct!(proj,
        targets().unwrap().len() => 1
    );

    expect_target!(proj, "uses-swift",
        direct_dependencies().len() => 1,
        language() => Some(Language::OBJC),
        detail().is_exe() => true,
        projid() => proj.id()
    );

    bvr.finalize()?;

    let spm_proj = bvr.get_project_by_name("hello-swift");
    let spm_proj = check_ok!(spm_proj);

    expect_struct!(spm_proj,
        targets().unwrap().len() => 1
    );

    expect_target!(spm_proj, "hello-swift",
        projid() => spm_proj.id(),
        detail().is_lib() => true,
        artifacts().next() => Some(ArtifactType::Library(LibraryArtifactType::Staticlib))
    );

    unsafe { beaver_frontend::close(bvr, rb)? }

    Ok(())
}

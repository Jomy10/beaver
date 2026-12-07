use std::error::Error;

use beaver::target::flag_writer::VecFlagWriter;
use beaver::target::{Dependency, DependencyData};
use beaver::target::params::{ArtifactType, Language, LibraryArtifactType};
use integration_tests::{check_ok, default_beaver, expect_struct, expect_target, init_log};

#[test]
fn parse() -> Result<(), Box<dyn Error>> {
    init_log();

    let (bvr, rb, _base_dir) = default_beaver("../examples/meson/beaver.rb")?;

    let proj = bvr.get_project_by_name("ImportMesonProjectExample");
    let proj = check_ok!(proj);

    expect_struct!(proj,
        targets().unwrap().len() => 1
    );

    expect_target!(proj, "test",
        direct_dependencies().len() => 1,
        language() => Some(Language::C),
        detail().is_exe() => true,
        projid() => proj.id()
    );

    bvr.finalize()?;

    let meson_proj = bvr.get_project_by_name("MesonProject");
    let meson_proj = check_ok!(meson_proj);

    expect_struct!(meson_proj,
        targets().unwrap().len() => 1
    );

    let library = expect_target!(meson_proj, "library",
        projid() => meson_proj.id(),
        detail().is_lib() => true,
        artifacts().next() => Some(ArtifactType::Library(LibraryArtifactType::Staticlib))
    );

    let dep = Dependency::new(DependencyData::ResolvedTarget { target: library, artifact: LibraryArtifactType::Staticlib });

    let mut cflags = VecFlagWriter::new();
    let mut linker_flags = VecFlagWriter::new();
    let mut artifact_implicit_dependencies = Vec::new();
    let mut object_implicit_dependencies = Vec::new();
    let mut artifact_input_files = Vec::new();
    let mut min_cstd = None;
    let mut min_cxxstd = None;
    let mut language = None;
    dep.resolved()?.link_against_flags(&mut cflags, &mut linker_flags, &mut artifact_implicit_dependencies, &mut object_implicit_dependencies, &mut artifact_input_files, &mut min_cstd, &mut min_cxxstd, &mut language)?;

    let expected_header_path = std::fs::canonicalize("../examples/meson/meson-project").unwrap().into_string().unwrap();
    cflags.as_slice().iter()
        .filter_map(|cflag| cflag.strip_prefix("-I"))
        .any(|header_path| header_path == expected_header_path);

    unsafe { beaver_frontend::close(bvr, rb)? }

    Ok(())
}

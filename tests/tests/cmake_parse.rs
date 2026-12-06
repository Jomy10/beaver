use std::error::Error;

use beaver::target::flag_writer::VecFlagWriter;
use beaver::target::{Dependency, DependencyData};
use beaver::target::params::{Language, LibraryArtifactType};
use integration_tests::{check_ok, default_beaver, expect_struct, expect_target, init_log};

#[test]
fn parse() -> Result<(), Box<dyn Error>> {
    init_log();

    let (bvr, rb, _base_dir) = default_beaver("../examples/cmake/beaver.rb")?;

    let proj = bvr.get_project_by_name("MyFileFormat");
    let proj = check_ok!(proj);

    expect_struct!(proj,
        name() => "MyFileFormat",
        targets().unwrap().len() => 1
    );

    expect_target!(proj, "MyFileFormat",
        direct_dependencies().len() => 1,
        language() => Some(Language::CXX),
        detail().is_exe() => true,
        projid() => proj.id()
    );

    bvr.finalize()?;

    let flatbuf_proj = bvr.get_project_by_name("FlatBuffers");
    let flatbuf_proj = check_ok!(flatbuf_proj);

    expect_struct!(flatbuf_proj,
        name() => "FlatBuffers",
    );

    expect_target!(flatbuf_proj, "flatc",
        detail().is_exe() => true,
        projid() => flatbuf_proj.id()
    );

    let flatbuffers = expect_target!(flatbuf_proj, "flatbuffers",
        language() => Some(Language::CXX),
        detail().is_lib() => true,
        projid() => flatbuf_proj.id()
    );

    let dep = Dependency::new(DependencyData::ResolvedTarget { target: flatbuffers, artifact: LibraryArtifactType::Staticlib });

    let mut cflags = VecFlagWriter::new();
    let mut linker_flags = VecFlagWriter::new();
    let mut artifact_implicit_dependencies = Vec::new();
    let mut object_implicit_dependencies = Vec::new();
    let mut artifact_input_files = Vec::new();
    let mut min_cstd = None;
    let mut min_cxxstd = None;
    let mut language = None;
    dep.resolved()?.link_against_flags(&mut cflags, &mut linker_flags, &mut artifact_implicit_dependencies, &mut object_implicit_dependencies, &mut artifact_input_files, &mut min_cstd, &mut min_cxxstd, &mut language)?;

    let lflags = linker_flags.as_slice();
    assert!(lflags.iter().find(|flag| flag.contains("flatbuffers.a")).is_none());

    unsafe { beaver_frontend::close(bvr, rb)? }

    Ok(())
}

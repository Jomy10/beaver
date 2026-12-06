use std::error::Error;
use std::sync::Arc;

use beaver::target::{DependencyResolved, Target};
use beaver::target::params::{Language, LibraryArtifactType};
use integration_tests::{AssertIn, check_ok, default_beaver, expect_struct, expect_target, init_log};
use itertools::Itertools;

#[test]
fn parse() -> Result<(), Box<dyn Error>> {
    init_log();

    let (bvr, rb, base_dir) = default_beaver("../examples/multi-project/beaver.rb")?;

    let lib_proj = bvr.get_project_by_name("Libraries");
    let lib_proj = check_ok!(lib_proj);

    expect_struct!(lib_proj,
        build_dir() in &base_dir.path().join("build"),
        base_dir() => std::path::absolute("../examples/multi-project")?.canonicalize()?.join("Libraries"),
        targets().unwrap().len() => 2
    );

    let cxxvec = expect_target!(lib_proj, "CXXVec",
        description() => Some("C API to vector of the C++ standard library".into()),
        language() => Some(Language::CXX)
    );

    assert_eq!(
        cxxvec.artifacts().map(|a| a.as_library().unwrap()).collect::<Vec<LibraryArtifactType>>(),
        vec![LibraryArtifactType::Staticlib]
    );

    let logger = expect_target!(lib_proj, "Logger",
        description() => Some("Logging implementation".into()),
        language() => Some(Language::C)
    );

    assert_eq!(
        logger.artifacts().sorted_by_key(|a| a.rank()).map(|a| a.as_library().unwrap()).collect::<Vec<LibraryArtifactType>>(),
        vec![LibraryArtifactType::Staticlib, LibraryArtifactType::Dynlib].into_iter().sorted_by_key(|a| a.rank()).collect_vec()
    );

    let main_proj = bvr.get_project_by_name("MainProject");
    let main_proj = check_ok!(main_proj);

    expect_struct!(main_proj,
        build_dir() in &base_dir.path().join("build"),
        base_dir() => std::path::absolute("../examples/multi-project")?.canonicalize()?,
        targets().unwrap().len() => 1
    );

    let target: Arc<Target> = expect_target!(main_proj, "Main",

    );

    let logger_dep = &target.direct_dependencies()[0];
    let logger_dep = logger_dep.resolved().as_ref().unwrap().to_owned();
    match logger_dep {
        DependencyResolved::Target(target, artifact) => {
            assert_eq!(target, &logger);
            assert_eq!(*artifact, LibraryArtifactType::Dynlib);
        },
        _ => panic!("expected target")
    }
    let cxxvec_dep = &target.direct_dependencies()[1];
    let cxxvec_dep = cxxvec_dep.resolved().as_ref().unwrap().to_owned();
    match cxxvec_dep {
        DependencyResolved::Target(target, artifact) => {
            assert_eq!(target, &cxxvec);
            assert_eq!(*artifact, LibraryArtifactType::Staticlib);
        },
        _ => panic!("expected target")
    }

    unsafe { beaver_frontend::close(bvr, rb)?; }

    Ok::<(), Box<dyn Error>>(())
}

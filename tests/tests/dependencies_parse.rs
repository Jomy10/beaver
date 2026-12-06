use std::error::Error;
use std::sync::Arc;

use beaver::target::{DependencyResolved, Target};
use beaver::target::params::{Language, LibraryArtifactType};
use integration_tests::{AssertIn, check_ok, default_beaver, expect_struct, expect_target, init_log};
use itertools::Itertools;

#[test]
fn parse() -> Result<(), Box<dyn Error>> {
    init_log();

    let (bvr, rb, base_dir) = default_beaver("../examples/dependencies/beaver.rb")?;

    let proj = bvr.get_project_by_name("MyProject");
    let proj = check_ok!(proj);

    expect_struct!(proj,
        build_dir() in &base_dir.path().join("build"),
        base_dir() => std::path::absolute("../examples/dependencies")?.canonicalize()?,
        targets().unwrap().len() => 2
    );

    let target: Arc<Target> = expect_target!(proj, "MyMathLibrary",
        direct_dependencies().len() => 0,
        language() => Some(Language::C),
        detail().is_lib() => true,
        projid() => proj.id(),
    );

    assert_eq!(
        target.artifacts().sorted_by_key(|a| a.rank()).map(|a| a.as_library().unwrap()).collect::<Vec<_>>(),
        vec![LibraryArtifactType::Staticlib, LibraryArtifactType::Dynlib].into_iter().sorted_by_key(|a| a.rank()).collect_vec()
    );

    let exe: Arc<Target> = expect_target!(proj, "MyExecutable",
        direct_dependencies().len() => 3
    );

    let dyndep = exe.direct_dependencies()[0].resolved().as_ref().unwrap().to_owned();
    match dyndep {
        DependencyResolved::Target(deptarget, artifact) => {
            // let (deptarget, artifact) = lazy.get().await.unwrap();
            assert_eq!(deptarget.id(), target.id());
            assert_eq!(deptarget.name(), target.name());
            assert_eq!(*artifact, LibraryArtifactType::Dynlib);
        },
        _ => panic!("Expected target")
    }

    let pkgconfig = &exe.direct_dependencies()[1];
    assert!(if let DependencyResolved::Flags { cflags:_, linker_flags:_ } = pkgconfig.resolved().as_ref().unwrap() { true } else { false });
    let systemlib = exe.direct_dependencies()[2].resolved().as_ref().unwrap().to_owned();
    match systemlib {
        DependencyResolved::Flags { cflags, linker_flags } => {
            assert_eq!(*cflags, vec![] as Vec<String>);
            assert_eq!(*linker_flags, vec!["-lpthread".to_string()]);
        },
        _ => panic!("Expected flags")
    }

    unsafe { beaver_frontend::close(bvr, rb)? }

    Ok(())
}

use std::error::Error;
use std::fs;
use std::sync::Arc;

use globtree::{GlobTree, WalkSettings};
use log::trace;
use target_lexicon::Triple;

use beaver::target::{Target, TargetType};
use beaver::target::params::{ArtifactType, Flags, Language, LibraryArtifactType};
use beaver::{Beaver, BeaverError, NinjaQuery, NinjaQueryInput, OptimizationMode};

/// Test that writing the ninja file succeeds and the rules we are expecting are present.
#[test]
fn ninja_write() -> Result<(), Box<dyn Error>> {
    colog::init();

    let temp_dir = tempdir::TempDir::new("beaver_test_ninja_write")?;
    let build_dir = temp_dir.path().join("build");
    let base_dir = temp_dir.path();

    trace!("build dir: {:?}", build_dir);

    let test_c = temp_dir.path().join("test.c");
    fs::write(&test_c, "#include <stdio.h>\nint main() { prinf(\"Hello world!\"\\n); return 0; }".as_bytes())?;

    let ctx = Beaver::new(
        base_dir,
        build_dir.as_path(),
        // Utf8PathBuf::from_path_buf(temp_dir.path().to_path_buf()).unwrap(),
        // Utf8PathBuf::from_path_buf(build_dir).unwrap(),
        None,
        Triple::host(),
        OptimizationMode::Debug,
        true, true
    )?;

    let id = ctx.new_project(String::from("MyProject"), temp_dir.path().to_path_buf().try_into().unwrap());
    let project = ctx.get_project(id)?;

    let target = Target::new_c(
        &project,
        TargetType::Library,
        "lib".into(),
        None,
        None,
        None,
        None,
        Language::C,
        Flags::new(vec!["-DPUBLIC".to_string()], vec!["-DPRIVATE".to_string()]),
        Flags::new(vec!["-lpublic".to_string()], vec!["-lprivate".to_string()]),
        Flags::new(vec![], vec![]),
        vec![ArtifactType::Library(LibraryArtifactType::Dynlib)],
        vec![],
        |base_dir| {
            GlobTree::new(["**/*.c"].into_iter())
                .map_err(Into::into)
                .and_then(|g| g.collect_matches(base_dir, WalkSettings::default()).map_err(|err| BeaverError::io(err, "test")))
        },
        None,
        None,
        false
    )?;

    project.add_target(target);

    ctx.finalize()?;

    assert_eq!(
        sorted(ctx.ninja_rules()?),
        sorted(vec!["phony", "ar", "cc", "link"])
    );

    assert_eq!(
        ctx.ninja_query(["MyProject:lib",].into_iter())?[0],
        NinjaQuery {
            name: "MyProject:lib".to_string(),
            input: NinjaQueryInput {
                rule: "phony".to_string(),
                inputs: vec!["MyProject:lib:dynlib".to_string()]
            },
            outputs: vec![]
        }
    );

    let query = ctx.ninja_query(["MyProject:lib:dynlib"].into_iter())?;
    let dylib_file = query[0].input.inputs[0].clone();

    let link = &ctx.ninja_query([dylib_file.as_str()].into_iter())?[0];
    assert_eq!(&link.name, &dylib_file);
    assert_eq!(&link.input.rule, "link");

    let cc = &ctx.ninja_query([link.input.inputs[0].as_str()].into_iter())?[0];
    assert_eq!(
        *cc,
        NinjaQuery {
            name: link.input.inputs[0].clone(),
            input: NinjaQueryInput {
                rule: "cc".to_string(),
                inputs: vec![test_c.to_str().unwrap().to_string()]
            },
            outputs: vec![dylib_file]
        }
    );
    Arc::try_unwrap(ctx).unwrap().close()?;

    drop(temp_dir);

    Ok(())
}

fn sorted<T: Ord>(mut v: Vec<T>) -> Vec<T> {
    v.sort();
    return v;
}

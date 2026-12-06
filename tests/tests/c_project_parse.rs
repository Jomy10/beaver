use std::error::Error;
use std::path::PathBuf;

use beaver::target::params::Language;
use camino::Utf8PathBuf;
use integration_tests::{AssertIn, check_ok, default_beaver, expect_struct, expect_target, init_log};
use itertools::Itertools;

#[test]
fn parse() -> Result<(), Box<dyn Error>> {
    init_log();

    let p = std::env::current_dir()?;
    let (bvr, rb, base_dir) = default_beaver("../examples/c-project/beaver.rb")?;

    assert_eq!(p, std::env::current_dir().unwrap());
    let main_c = std::fs::canonicalize("../examples/c-project/src/main.c").unwrap().into_string().unwrap();
    dbg!(&main_c);

    let proj = bvr.get_project_by_name("MyProject");
    let proj = check_ok!(proj);

    expect_struct!(proj,
        name() => "MyProject",
        build_dir() in &base_dir.path().join("build"),
        base_dir() => std::path::absolute("../examples/c-project")?.canonicalize()?,
        targets().unwrap().len() => 1
    );

    expect_target!(proj, "HelloWorld",
        direct_dependencies().len() => 0,
        language() => Some(Language::C),
        detail().is_exe() => true,
        projid() => proj.id()
    );

    bvr.finalize().unwrap();

    assert_eq!(
        bvr.ninja_commands()?
            .iter()
            .map(|path| Utf8PathBuf::from(path).file_name().unwrap().to_string())
            .sorted()
            .collect::<Vec<String>>(),
        vec!["main.c", "main.c.o", "HelloWorld"]
            .into_iter()
            .map(|v| v.to_string())
            .sorted()
            .collect::<Vec<String>>(),
    );
    assert!(bvr.ninja_commands().unwrap().contains(&main_c));

    let exe_phony = &bvr.ninja_query(["MyProject:HelloWorld:exe"].into_iter())?[0];
    assert_eq!(exe_phony.input.rule, "phony");
    assert_eq!(exe_phony.input.inputs.len(), 1);
    let exe = &bvr.ninja_query(exe_phony.input.inputs.iter().map(|s| s.as_str()))?[0];
    assert_eq!(exe.input.inputs.len(), 1);
    assert_eq!(exe.input.rule, "link");
    assert_eq!(PathBuf::from(&exe.input.inputs[0]).file_name().unwrap(), "main.c.o");
    let object = &bvr.ninja_query(exe.input.inputs.iter().map(|s| s.as_str()))?[0];
    assert_eq!(object.input.inputs.len(), 1);
    assert_eq!(object.input.inputs[0], main_c);
    assert_eq!(object.input.rule, "cc");

    unsafe { beaver_frontend::close(bvr, rb)? }

    Ok(())
}

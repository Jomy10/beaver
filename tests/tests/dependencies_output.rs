use std::error::Error;
use std::process::{Command, Stdio};

use beaver::target::params::ExecutableArtifactType ;
use integration_tests::{default_beaver, init_log, tree} ;

#[test]
fn output() -> Result<(), Box<dyn Error>> {
    init_log();

    let (bvr, rb, base_dir) = default_beaver("../examples/dependencies/beaver.rb")?;

    bvr.finalize()?;

    dbg!("{}", tree(&base_dir));

    let target = bvr.get_target("MyExecutable")?;
    let res = bvr.build(&[target.clone()]);
    dbg!("{}", tree(&base_dir));
    dbg!("{}", std::fs::read_to_string(&bvr.ninja_file())?);
    res?;
    let artifact_file = target.artifact_dir()
        .join(ExecutableArtifactType::Executable.file_name(target.name())?);

    let output = Command::new(std::path::absolute(artifact_file)?)
        .stdout(Stdio::piped())
        .output()?;

    assert!(output.status.success());

    assert_eq!(
        String::from_utf8(output.stdout)?,
        "1 + 2 = 3\nuuid_is_null = 1\n"
    );

    unsafe { beaver_frontend::close(bvr, rb)? }

    Ok(())
}

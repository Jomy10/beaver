use std::error::Error;
use std::process::{Command, Stdio};

use beaver::target::params::ExecutableArtifactType;
use integration_tests::{default_beaver, init_log};

#[test]
fn output() -> Result<(), Box<dyn Error>> {
    init_log();

    let (bvr, rb, _base_dir) = default_beaver("../examples/multi-project/beaver.rb")?;

    bvr.finalize()?;

    let target = bvr.get_target("Main")?;
    bvr.build(&[target.clone()])?;
    let artifact_file = target.artifact_dir()
        .join(ExecutableArtifactType::Executable.file_name(&target.name())?);

    let output = Command::new(std::path::absolute(artifact_file)?)
        .stdout(Stdio::piped())
        .output()?;

    assert!(output.status.success());

    assert_eq!(
        String::from_utf8(output.stdout)?,
        "cmp = 0\nbuffer = [INFO] Hello world\n"
    );

    unsafe { beaver_frontend::close(bvr, rb)? }

    Ok(())
}

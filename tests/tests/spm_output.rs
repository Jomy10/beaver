use std::error::Error;
use std::process::{Command, Stdio};

use beaver::target::params::ExecutableArtifactType;
use integration_tests::{default_beaver, init_log};
use regex::regex;

#[test]
fn output() -> Result<(), Box<dyn Error>> {
    init_log();

    let (bvr, rb, _base_dir) = default_beaver("../examples/spm/beaver.rb")?;

    bvr.finalize()?;

    println!("{}", std::fs::read_to_string(bvr.ninja_file()).unwrap());

    let target = bvr.get_target("uses-swift")?;
    bvr.build(&[target.clone()]).unwrap();
    let artifact_file = target.artifact_path(ExecutableArtifactType::Executable.into()).unwrap();

    let output = Command::new(std::path::absolute(artifact_file)?)
        .stderr(Stdio::inherit())
        .stdout(Stdio::piped())
        .output()?;

    assert!(output.status.success());

    assert!(regex!(r#"Hello .*"#).is_match(&String::from_utf8(output.stdout)?));

    unsafe { beaver_frontend::close(bvr, rb)? }

    Ok(())
}

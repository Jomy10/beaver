use std::error::Error;
use std::process::{Command, Stdio};

use beaver::target::params::ExecutableArtifactType;
use integration_tests::{default_beaver, init_log};
use regex::regex;

#[test]
fn output() -> Result<(), Box<dyn Error>> {
    init_log();

    let (bvr, rb, _base_dir) = default_beaver("../examples/objc/beaver.rb")?;

    bvr.finalize()?;

    let target = bvr.get_target("hello_objc")?;
    bvr.build(&[target.clone()])?;

    let artifact = target.artifact_dir().join(ExecutableArtifactType::Executable.file_name(target.name())?);
    let out = Command::new(artifact)
        .stderr(Stdio::piped())
        .output()?;

    assert!(out.status.success());

    let stderr = String::from_utf8(out.stderr)?;
    dbg!(&stderr);
    assert!(regex!(".* Hello Beaver\n$").is_match(&stderr));

    unsafe { beaver_frontend::close(bvr, rb)? };

    Ok(())
}

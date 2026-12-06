use std::error::Error;
use std::process::{Command, Stdio};

use beaver::target::params::{ArtifactType, ExecutableArtifactType};
use integration_tests::{default_beaver, init_log, try_capture_stdout};

#[test]
fn output() -> Result<(), Box<dyn Error>> {
    init_log();

    let (bvr, rb, base_dir) = default_beaver("../examples/phase-hooks/beaver.rb")?;

    bvr.finalize()?;

    let out = try_capture_stdout(|| bvr.build(&[]))?;
    assert!(out.starts_with("Generating header...\n"), "{}", out);
    assert!(out.ends_with("I can also run after a phase!\n"), "{}", out);

    let target = bvr.get_target("ExeUsingGeneratedFile")?;
    let artifact = target.artifact_path(ArtifactType::Executable(ExecutableArtifactType::Executable)).unwrap();

    let out = Command::new(artifact)
        .current_dir(base_dir.path())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .output()
        .unwrap();

    assert!(out.status.success());

    let out = String::from_utf8(out.stdout)?;

    assert_eq!(out, "I AM GENERATED\n");

    unsafe { beaver_frontend::close(bvr, rb)? }

    Ok(())
}

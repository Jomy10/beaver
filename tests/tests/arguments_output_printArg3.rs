use std::error::Error;

use integration_tests::{capture_stdout, default_beaver_with_args, init_log};

#[test]
fn output() -> Result<(), Box<dyn Error>> {
    init_log();

    let (bvr, rb, _base_dir) = default_beaver_with_args(
        "../examples/arguments/beaver.rb",
        [
            String::from("--argument-name"), String::from("sdl-version"),
            String::from("--sdl-version"), String::from("3")
        ].into_iter()
    )?;

    rb.execute("$stdout.sync = true\n$stderr.sync = true".to_string())?;
    bvr.finalize()?;

    let out = capture_stdout(|| bvr.call_cmd("printArg").unwrap());
    assert_eq!(out, "3\n");

    unsafe { beaver_frontend::close(bvr, rb)? }

    Ok(())
}

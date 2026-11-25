use std::error::Error;

use integration_tests::{capture_stdout, capture_stdout_stderr, default_beaver, init_log};

#[test]
fn output() -> Result<(), Box<dyn Error>> {
    init_log();

    let (bvr, rb, _base_dir) = default_beaver("../examples/arguments/beaver.rb")?;

    rb.execute("$stdout.sync = true\n$stderr.sync = true".to_string())?;
    bvr.finalize()?;

    let out = capture_stdout(|| bvr.call_cmd("helloWorld").unwrap());
    assert_eq!(out, "Hello world\n");

    // TODO
    // assert_eq!(bvr.default_cmd(), Some("helloWorld".to_string()));

    let (out, err) = capture_stdout_stderr(|| bvr.call_cmd("shellCommand").unwrap());
    assert_eq!(out, "Hello world!\nHello world!\n");
    let pathext = utils::pathext();
    let which_echo = utils::which("echo", utils::path().unwrap().iter(), pathext.as_ref().map(|v| v.as_slice()));
    assert_eq!(err, format!("echo 'Hello world!'\n{} \"Hello world!\"\n", which_echo.unwrap().to_str().unwrap()));

    unsafe { beaver_frontend::close(bvr, rb)? }

    Ok(())
}

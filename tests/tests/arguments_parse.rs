use std::error::Error;

use integration_tests::{default_beaver, init_log};
use itertools::Itertools;

#[test]
fn parse() -> Result<(), Box<dyn Error>> {
    init_log();

    let (bvr, rb, _base_dir) = default_beaver("../examples/arguments/beaver.rb")?;

    assert_eq!(
        bvr.available_cmds().sorted().collect_vec(),
        vec!["helloWorld", "shellCommand", "printArg"].into_iter().sorted().collect_vec()
    );

    unsafe { beaver_frontend::close(bvr, rb)? }

    Ok(())
}

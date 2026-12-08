use crate::tools;
use crate::lazy::ConstLazy;
use crate::backend::ninja::Rule;

pub static CC: ConstLazy<Rule<'static>> = ConstLazy::new(|| {
    Rule {
        name: "cc".into(),
        command: format!("{} $cflags -MD -MF $out.d -c $in -o $out", tools::CC.get().invoke_str()).into(),
        description: Some("cc $in > $out".into()),
        deps: Some("gcc".into()),
        depfile: Some("$out.d".into()),
        pool: None
    }
});

pub static CXX: ConstLazy<Rule<'static>> = ConstLazy::new(|| {
    Rule {
        name: "cxx".into(),
        command: format!("{} $cflags -MD -MF $out.d -c $in -o $out", tools::CXX.get().invoke_str()).into(),
        description: Some("cc $in > $out".into()),
        deps: Some("gcc".into()),
        depfile: Some("$out.d".into()),
        pool: None
    }
});

pub static OBJC: ConstLazy<Rule<'static>> = ConstLazy::new(|| {
    Rule {
        name: "objc".into(),
        command: format!("{} -x objective-c $cflags -MD -MF $out.d -c $in -o $out", tools::CC.get().invoke_str()).into(),
        description: Some("objc $in > $out".into()),
        deps: Some("gcc".into()),
        depfile: Some("$out.d".into()),
        pool: None
    }
});

pub static OBJCXX: ConstLazy<Rule<'static>> = ConstLazy::new(|| {
    Rule {
        name: "objcxx".into(),
        command: format!("{} -x objective-cxx $cflags -MD -MF $out.d -c $in -o $out", tools::CXX.get().invoke_str()).into(),
        description: Some("objcxx $in > $out".into()),
        deps: Some("gcc".into()),
        depfile: Some("$out.d".into()),
        pool: None
    }
});

pub static LINK: ConstLazy<Rule<'static>> = ConstLazy::new(|| {
    Rule {
        name: "link".into(),
        command: format!("{} $linkerFlags $in -o $out", tools::LINKER.get().invoke_str()).into(),
        description: Some("linking $out".into()),
        ..Default::default()
    }
});

pub static LINKXX: ConstLazy<Rule<'static>> = ConstLazy::new(|| {
    Rule {
        name: "linkxx".into(),
        command: format!("{} $linkerFlags $in -o $out", tools::LINKERXX.get().invoke_str()).into(),
        description: Some("linking $out".into()),
        ..Default::default()
    }
});

pub static JSLIB_C: ConstLazy<Rule<'static>> = ConstLazy::new(|| {
    Rule {
        name: "jslib_c".into(),
        command: format!("{} $linkerFlags $in -o $out", tools::CC.get().invoke_str()).into(),
        description: Some("creating $out".into()),
        ..Default::default()
    }
});

pub static JSLIB_CXX: ConstLazy<Rule<'static>> = ConstLazy::new(|| {
    Rule {
        name: "jslib_cxx".into(),
        command: format!("{} $linkerFlags $in -o $out", tools::CXX.get().invoke_str()).into(),
        description: Some("creating $out".into()),
        ..Default::default()
    }
});

pub static AR: ConstLazy<Rule<'static>> = ConstLazy::new(|| {
    Rule {
        name: "ar".into(),
        command: format!("{} -rc $out $in", tools::AR.get().invoke_str()).into(),
        description: Some("creating $out".into()),
        ..Default::default()
    }
});

pub static CALLBACK: ConstLazy<Rule<'static>> = ConstLazy::new(|| {
    Rule {
        name: "callback".into(),
        command: "$beaver --internal callback $callback_socket $name".into(),
        description: Some("build $name".into()),
        deps: None,
        depfile: None,
        pool: Some("callback".into()),
    }
});

pub static NINJA: ConstLazy<Rule<'static>> = ConstLazy::new(|| {
    Rule {
        name: "ninja".into(),
        command: format!("{} -C $ninjaBaseDir -f $ninjaFile $targets", tools::NINJA.get().as_path()).into(),
        description: Some("building $targets".into()),
        deps: None,
        depfile: None,
        pool: Some("external".into()),
    }
});

pub static MESON: ConstLazy<Rule<'static>> = ConstLazy::new(|| {
    Rule {
        name: "meson".into(),
        command: format!("{} compile -C $mesonBuildDir -j 0 $target", tools::MESON.get().as_path()).into(),
        description: Some("building $target".into()),
        deps: None,
        depfile: None,
        pool: Some("external".into()),
    }
});

pub static SWIFT: ConstLazy<Rule<'static>> = ConstLazy::new(|| {
    Rule {
        name: "swift".into(),
        command: format!("{} build --package-path $baseDir --product $product -Xswiftc -emit-objc-header $flags", tools::SWIFT.get().as_path()).into(),
        description: Some("building $product".into()),
        deps: None,
        depfile: None,
        pool: Some("external".into()),
    }
});

pub static CARGO_WORKSPACE: ConstLazy<Rule<'static>> = ConstLazy::new(|| {
    Rule {
        name: "cargo_workspace".into(),
        command: format!("cd $workspaceDir && {} build $cargoArgs --package $target", tools::CARGO.get().as_path()).into(),
        description: Some("building $target".into()),
        deps: None,
        depfile: None,
        pool: Some("external".into())
    }
});

pub static CARGO: ConstLazy<Rule<'static>> = ConstLazy::new(|| {
    Rule {
        name: "cargo".into(),
        command: format!("cd $cargoDir && {} build $cargoArgs", tools::CARGO.get().as_path()).into(),
        description: Some("building $cargoDir".into()),
        deps: None,
        depfile: None,
        pool: Some("external".into())
    }
});

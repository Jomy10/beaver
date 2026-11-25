// TODO: reimplement

use std::cell::RefCell;
use std::mem::swap;
use std::path::PathBuf;
use std::process::Command;

use beaver::tools;
use camino::Utf8PathBuf;
use log::warn;
use magnus::value::ReprValue;

use crate::args::Args;
use crate::ext::StringOrSymbol;
use crate::safe_access::SafeAccessRubyValue;
use crate::{BeaverRubyError, get_ctx, get_ctx_arc};

fn find_arg_pos(args: &[Option<String>], full_name: Option<&str>, short_name: Option<char>) -> Option<usize> {
    for i in 0..args.len() {
        let Some(arg_name) = &args[i] else {
            continue;
        };

        if !arg_name.starts_with("-") { continue; }
        if arg_name.len() == 1 { continue; }
        if arg_name.chars().nth(1).unwrap() == '-' {
            if arg_name.len() == 2 { continue; }
            let Some(full_name) = full_name else { continue };
            let arg = &arg_name[2..];
            if arg == full_name {
                return Some(i);
            }
        } else {
            if arg_name.len() != 2 { continue; }
            let Some(short_name) = short_name else { continue };
            if arg_name.chars().nth(1).unwrap() == short_name {
                return Some(i);
            }
        }
    }

    return None;
}

/// Returns true if flag is present, false otherwise. Removes the flag from the args
fn get_flag(args: &RefCell<Vec<Option<String>>>, full_name: Option<&str>, short_name: Option<char>) -> bool {
    let mut args = args.borrow_mut();
    let Some(pos) = find_arg_pos(args.as_slice(), full_name, short_name) else {
        return false;
    };
    args.remove(pos);
    return true;
}

fn get_arg(args: &RefCell<Vec<Option<String>>>, full_name: Option<&str>, short_name: Option<char>) -> Result<Option<String>, BeaverRubyError> {
    let mut args = args.borrow_mut();
    let Some(pos) = find_arg_pos(args.as_slice(), full_name, short_name) else {
        return Ok(None);
    };
    if args.len() == pos + 1 {
        return Err(BeaverRubyError::ArgPassedAsOption(full_name.map(ToString::to_string).or(short_name.map(|v| v.to_string())).unwrap_or(String::new())));
    }

    if args[pos + 1].is_none() {
        return Err(BeaverRubyError::ConsumedArgumentValue(full_name.map(ToString::to_string).or(short_name.map(|v| v.to_string())).unwrap_or(String::new())));
    };

    let mut val = None;
    swap(&mut args[pos + 1], &mut val);

    Ok(val)
}

fn parse_ruby_args(args: &[magnus::Value], fnname: &str) -> Result<(Option<String>, Option<char>, Option<magnus::Value>), magnus::Error> {
    let args = magnus::scan_args::scan_args::<
        (String,), // required
        (Option<String>,), // optional
        (), // splat
        (), // trailing
        magnus::RHash, // keyword
        () // block
    >(args)?;

    let mut long_name: Option<String> = None;
    let mut short_name: Option<char> = None;

    if args.required.0.len() == 1 {
        short_name = Some(args.required.0.chars().next().unwrap());
    } else {
        long_name = Some(args.required.0);
    }

    if let Some(second_arg) = args.optional.0 {
        if second_arg.len() == 1 {
            if short_name.is_none() {
                short_name = Some(second_arg.chars().next().unwrap());
            } else {
                long_name = short_name.map(|v| v.to_string());
                short_name = Some(second_arg.chars().next().unwrap());
            }
        } else {
            if long_name.is_none() {
                long_name = Some(second_arg);
            } else {
                return Err(BeaverRubyError::InvalidShortName(second_arg).into());
            }
        }
    }

    let mut opt_args = Args::new(fnname).with_arg("default");
    args.keywords.foreach(|key: magnus::Symbol, value: magnus::Value| {
        opt_args.set(key.name()?.as_ref(), value)?;
        Ok(magnus::r_hash::ForEach::Continue)
    })?;
    let default = opt_args.get_value("default")?;

    return Ok((long_name, short_name, default));
}

fn arg(ruby: &magnus::Ruby, args: &[magnus::Value]) -> Result<Option<magnus::Value>, magnus::Error> {
    let ctx = get_ctx();
    let (full_name, short_name, default) = parse_ruby_args(args, "opt")?;
    let Some(opt) = get_arg(ctx.args(), full_name.as_ref().map(|v| v.as_str()), short_name)? else {
        return Ok(default);
    };

    // Default specified -> parse the argument to the correct type
    if let Some(default) = default {
        if magnus::RFloat::from_value(default).is_some() {
            let f: f64 = opt.parse().map_err(|err| BeaverRubyError::ArgParseError {
                arg: full_name.or(short_name.map(|c| c.to_string())).unwrap(),
                value: opt,
                expected_type: "Float",
                error: Box::new(err)
            })?;
            return Ok(Some(ruby.float_from_f64(f).as_value()))
        } else if magnus::Fixnum::from_value(default).is_some() || magnus::RBignum::from_value(default).is_some() {
            let i: i64 = opt.parse().map_err(|err| BeaverRubyError::ArgParseError {
                arg: full_name.or(short_name.map(|c| c.to_string())).unwrap(),
                value: opt,
                expected_type: "Integer",
                error: Box::new(err)
            })?;
            return Ok(Some(ruby.integer_from_i64(i).as_value()));
        } else if magnus::Symbol::from_value(default).is_some() {
            return Ok(Some(ruby.to_symbol(opt).as_value()));
        } else if magnus::value::Qtrue::from_value(default).is_some() || magnus::value::Qfalse::from_value(default).is_some() {
            let s = ruby.str_new(&opt);
            let b = s.to_bool();
            return Ok(Some(magnus::IntoValue::into_value_with(b, ruby)));
        }

        if !(default.is_nil() || magnus::RString::from_value(default).is_some()) {
            warn!("Couldn't determine type for `arg` based on default value. Default value is {:?}, which is not supported, defaulting to a string", default.inspect());
        }
    }

    return Ok(Some(ruby.str_new(&opt).as_value()));
}

fn flag(ruby: &magnus::Ruby, args: &[magnus::Value]) -> Result<magnus::Value, magnus::Error> {
    let ctx = get_ctx();
    let (full_name, short_name, default) = parse_ruby_args(args, "opt")?;
    if get_flag(ctx.args(), full_name.as_ref().map(|v| v.as_str()), short_name) {
        return Ok(ruby.qtrue().as_value())
    }

    let no = full_name.as_ref().map(|v| format!("no-{v}"));
    if get_flag(ctx.args(), no.as_ref().map(|v| v.as_str()), None) {
        Ok(ruby.qfalse().as_value())
    } else if let Some(default) = default {
        Ok(default)
    } else {
        Ok(ruby.qfalse().as_value()) // system default
    }
}

fn cmd(args: &[magnus::Value]) -> Result<(), magnus::Error> {
    let ctx = get_ctx_arc();
    let bvr = ctx.beaver().map_err(BeaverRubyError::from)?;

    let args = magnus::scan_args::scan_args::<
        (StringOrSymbol,), // required
        (), // optional
        (), // splat
        (), // trailing
        (), // keyword
        magnus::block::Proc // block
    >(args)?;

    let cmd_name = args.required.0;
    let proc = SafeAccessRubyValue(magnus::value::Opaque::from(args.block.as_value()), ctx.clone());

    // let f = BeaverRubyContext::block_on_thread;
    // let sender = ctx.work_tx().clone();
    // let thread_id = ctx.thread_id();
    bvr.add_cmd(&cmd_name.as_cow()?, Box::new(move || {
        proc.call_proc().map_err(|err| Box::new(BeaverRubyError::from(err)) as _)
        // BeaverRubyContext::block_on_thread(&sender, thread_id, move || {
        //     proc.call(())
        //         .map(|_| ())
        //         .map_err(BeaverRubyError::from)
        // }).map_err(|err| Box::new(err) as _)
    }));

    Ok(())
}

fn sh(args: &[magnus::Value]) -> Result<(), magnus::Error> {
    let ruby = magnus::Ruby::get().unwrap();
    let args = magnus::scan_args::scan_args::<
        (String,), // required
        (),
        magnus::RArray, // splat
        (),
        (),
        ()
    >(args)?;

    let console_style = console::Style::new().fg(console::Color::Color256(8));

    let mut process = if args.splat.len() == 0 {
        // We puts on the ruby stdout, so that buffering applies consistently
        let _: magnus::Value = ruby.class_object().funcall("warn", (format!("{}", console_style.apply_to(&args.required.0)),))?;

        // eprintln!("{}", );

        Command::new(tools::SH.get())
            .args(["-c", &args.required.0])
            .spawn()
            .map_err(|err| BeaverRubyError::Io(err, None))
    } else {
        let cmd = args.required.0;

        let cmd = if std::fs::exists(&cmd).unwrap_or(false) {
            // local path to a command
            PathBuf::from(cmd)
        } else {
            // command name (not path)
            let path = tools::ENV_PATH.get();
            let pathext = tools::ENV_PATHEXT.get();
            let Some(cmd) = utils::which(&cmd, path.iter(), pathext.as_ref().map(|v| v.as_slice())) else {
                return Err(BeaverRubyError::NotACommand(cmd).into());
            };

            cmd
        };

        let splat = args.splat.into_iter();
        let args = splat.map(|v| v.to_string()).collect::<Vec<_>>();

        let cmd_str = cmd.to_string_lossy().to_string()
            + args.iter()
                .map(|v| format!("\"{v}\""))
                .fold(String::new(), |acc, v| acc + " " + v.as_str()).as_str();
        let _: magnus::Value = ruby.class_object().funcall("warn", (format!("{}", console_style.apply_to(cmd_str)),))?;
        // eprintln!("{}", console_style.apply_to(cmd_str));

        Command::new(cmd)
            .args(args)
            .spawn()
            .map_err(|err| BeaverRubyError::Io(err, None))
    }?;

    let exit_status = process.wait().map_err(|err| BeaverRubyError::Io(err, None))?;

    if exit_status.success() {
        Ok(())
    } else {
        Err(BeaverRubyError::ShExitFailure(exit_status).into())
    }
}

fn split_args(ruby: &magnus::Ruby, args: String) -> Result<magnus::RArray, magnus::Error> {
    match shlex::split(&args) {
        Some(args) => Ok(ruby.ary_from_vec(args)),
        None => Err(BeaverRubyError::ErroneousSplitArgsInput(args).into())
    }
}

fn which(ruby: &magnus::Ruby, prog: String) -> Result<Option<magnus::RString>, magnus::Error> {
    let path = tools::ENV_PATH.get();
    let pathext = tools::ENV_PATHEXT.get();

    let Some(cmdpath) = utils::which(&prog, path.iter(), pathext.as_ref().map(|v| v.as_slice())) else {
        return Ok(None);
    };

    let cmdpath = Utf8PathBuf::try_from(cmdpath).map_err(BeaverRubyError::from)?;
    return Ok(Some(ruby.str_new(cmdpath.as_str())));
}

pub fn register(ruby: &magnus::Ruby) -> Result<(), BeaverRubyError> {
    ruby.define_global_function("arg", magnus::function!(arg, -1))?;
    ruby.define_global_function("flag", magnus::function!(flag, -1))?;
    ruby.define_global_function("cmd", magnus::function!(cmd, -1))?;
    ruby.define_global_function("sh", magnus::function!(sh, -1))?;
    ruby.define_global_function("split_args", magnus::function!(split_args, 1))?;
    ruby.define_global_function("which", magnus::function!(which, 1))?;

    Ok(())
}

// use std::collections::LinkedList;
// use std::path::PathBuf;
// use std::process::Command;
//
// use beaver::BeaverError;
// use log::*;
// use magnus::rb_sys::AsRawValue;
// use magnus::value::ReprValue;
// use utils::UnsafeSendable;
//
// use crate::BeaverRubyError;
//
// // Parse ruy function args for opt/arg
// fn parse_ruby_args(args: &[magnus::Value]) -> Result<(Option<String>, Option<String>, Option<magnus::Value>), magnus::Error> {
//     let args = magnus::scan_args::scan_args::<
//         (String,), // required
//         (Option<String>,), // optional
//         (), // splat
//         (), // trailing
//         magnus::RHash, // keyword
//         () // block
//     >(args)?;
//
//     let mut long_name: Option<String> = None;
//     let mut short_name: Option<String> = None;
//
//     if args.required.0.len() == 1 {
//         short_name = Some(args.required.0);
//     } else {
//         long_name = Some(args.required.0);
//     }
//
//     if let Some(second_arg) = args.optional.0 {
//         if second_arg.len() == 1 {
//             if short_name.is_none() {
//                 short_name = Some(second_arg);
//             } else {
//                 long_name = short_name;
//                 short_name = Some(second_arg);
//             }
//         } else {
//             if long_name.is_none() {
//                 long_name = Some(second_arg);
//             } else {
//                 return Err(BeaverRubyError::ArgumentError(format!("Cannot use {} as a short name for `opt`", second_arg)).into());
//             }
//         }
//     }
//
//     let mut default: Option<magnus::Value> = None;
//     args.keywords.foreach(|key: magnus::Symbol, value: magnus::Value| {
//         match key.name()?.as_ref() {
//             "default" => {
//                 default = Some(value);
//                 Ok(magnus::r_hash::ForEach::Continue)
//             },
//             _ => Err(BeaverRubyError::ArgumentError(format!("Invalid argument `{}` for function `opt`", key.to_string())).into()),
//         }
//     })?;
//
//     return Ok((long_name, short_name, default));
// }
//
// fn arg_position(args: &mut LinkedList<String>, full_name: Option<&str>, short_name: Option<&str>) -> Option<usize> {
//     for (i, arg) in args.iter().enumerate() {
//         if !arg.starts_with("-") { continue }
//         if arg.len() == 1 { continue }
//         if arg.chars().nth(1).unwrap() == '-' {
//             if arg.len() == 2 { continue }
//             let Some(full_name) = full_name else { continue };
//             let arg = &arg[2..];
//             if arg == full_name {
//                 return Some(i);
//             }
//         } else {
//             let Some(short_name) = short_name else { continue };
//             let arg = &arg[1..];
//             if arg == short_name {
//                 return Some(i);
//             }
//         }
//     }
//
//     return None;
// }
//
// // TODO: create linked list which can delete an element from a cursor (LinkedList::remove is O(n) because it has to walke the list from the beginning
// // if can delete using a cursor, we wouldn't have to walke from the beginning)
// fn get_opt(args: &mut LinkedList<String>, full_name: Option<&str>, short_name: Option<&str>) -> crate::Result<Option<String>> {
//     if let Some(i) = arg_position(args, full_name, short_name) {
//         let arg_len = args.len();
//         let arg = args.remove(i);
//         if arg_len <= i + 1 {
//             return Err(BeaverRubyError::CLIArgumentError(format!("Expected a value for {}", arg)));
//         }
//         return Ok(Some(args.remove(i)));
//     } else {
//         Ok(None)
//     }
// }
//
// fn opt(ruby: &magnus::Ruby, args: &[magnus::Value]) -> Result<magnus::Value, magnus::Error> {
//     let ctx = CTX.get().unwrap();
//
//     let (long_name, short_name, default) = parse_ruby_args(args)?;
//
//     let mut args = ctx.args.borrow_mut();
//     let value: Option<String> = get_opt(&mut args, long_name.as_deref(), short_name.as_deref())?;
//     drop(args);
//
//     if let Some(default) = default {
//         let default_value = default.as_raw();
//         let default_value_type = unsafe { rb_sys::RB_TYPE(default_value) };
//
//         if let Some(value) = value {
//             match default_value_type {
//                 rb_sys::ruby_value_type::RUBY_T_FLOAT => match value.parse::<f64>() {
//                     Ok(f) => Ok(ruby.float_from_f64(f).as_value()),
//                     Err(err) => Err(BeaverRubyError::from(err).into()),
//                 },
//                 rb_sys::ruby_value_type::RUBY_T_NIL |
//                 rb_sys::ruby_value_type::RUBY_T_STRING => Ok(ruby.str_new(&value).as_value()),
//                 rb_sys::ruby_value_type::RUBY_T_FIXNUM |
//                 rb_sys::ruby_value_type::RUBY_T_BIGNUM => match value.parse::<i64>() {
//                     Ok(i) => Ok(ruby.integer_from_i64(i).as_value()),
//                     Err(err) => Err(BeaverRubyError::from(err).into()),
//                 },
//                 rb_sys::ruby_value_type::RUBY_T_TRUE |
//                 rb_sys::ruby_value_type::RUBY_T_FALSE => match value.parse::<bool>() {
//                     Ok(b) => Ok(match b {
//                         true => ruby.qtrue().as_value(),
//                         false => ruby.qfalse().as_value(),
//                     }),
//                     Err(err) => Err(BeaverRubyError::from(err).into()),
//                 },
//                 rb_sys::ruby_value_type::RUBY_T_SYMBOL => Ok(ruby.to_symbol(value).as_value()),
//                 ty => {
//                     warn!("Couldn't determine type for `arg`. Default value is {:?} which is not supported, defaulting to string", ty);
//                     Ok(ruby.str_new(&value).as_value())
//                 }
//             }
//         } else {
//             Ok(default)
//         }
//     } else {
//         if let Some(value) = value {
//             Ok(ruby.str_new(&value).as_value())
//         } else {
//             Ok(ruby.qnil().as_value())
//         }
//     }
// }
//
// /// Returns true if present
// fn get_flag(args: &mut LinkedList<String>, full_name: Option<&str>, short_name: Option<&str>) -> crate::Result<bool> {
//     if let Some(i) = arg_position(args, full_name, short_name) {
//         _ = args.remove(i);
//         Ok(true)
//     } else {
//         Ok(false)
//     }
// }
//
// fn flag(ruby: &magnus::Ruby, args: &[magnus::Value]) -> Result<magnus::Value, magnus::Error> {
//     let ctx = CTX.get().unwrap();
//
//     let (long_name, short_name, default) = parse_ruby_args(args)?;
//
//     // no-[flag]
//     if let Some(default) = default {
//         if default.is_nil() || default.is_kind_of(ruby.class_true_class()) {
//             let mut args = ctx.args.borrow_mut();
//             let flag_present: bool = get_flag(&mut args, long_name.as_ref().map(|str| "no-".to_string() + str.as_str()).as_deref(), None)?;
//             if flag_present {
//                 return Ok(ruby.qfalse().as_value());
//             }
//         }
//     }
//
//     let mut args = ctx.args.borrow_mut();
//     let flag_present: bool = get_flag(&mut args, long_name.as_deref(), short_name.as_deref())?;
//     drop(args);
//
//     if flag_present {
//         return Ok(ruby.qtrue().as_value());
//     }
//
//     if let Some(default) = default {
//         return Ok(default);
//     } else {
//         return Ok(ruby.qfalse().as_value());
//     }
// }
//
// fn cmd(args: &[magnus::Value]) -> Result<(), magnus::Error> {
//     let context = &CTX.get().unwrap().context();
//
//     let args = magnus::scan_args::scan_args::<
//         (String,), // required
//         (), // optional
//         (), // splat
//         (), // trailing
//         (), // keyword
//         magnus::block::Proc // block
//     >(args)?;
//
//     let cmd_name = args.required.0;
//     let proc = UnsafeSendable::new(args.block);
//
//     context.add_command(cmd_name, Box::new(move || {
//         let ctx = CTX.get().unwrap();
//         ctx.block_execute_on(Box::new(move || {
//             unsafe { proc.value() }.call(())
//                 .map(|v| { /*trace!("ruby val: {:?}", v);*/ let _: magnus::Value = v; (); })
//                 .map_err(BeaverRubyError::from)
//         })).map_err(|err| Box::new(err) as Box<dyn std::error::Error>)
//     })).map_err(BeaverRubyError::from)?;
//
//     Ok(())
// }
//
// fn sh(args: &[magnus::Value]) -> Result<(), magnus::Error> {
//     let args = magnus::scan_args::scan_args::<
//         (String,), // required
//         (),
//         magnus::RArray, // splat
//         (),
//         (),
//         ()
//     >(args)?;
//
//     let console_style = console::Style::new().fg(console::Color::Color256(8));
//
//     let mut process = if args.splat.len() == 0 {
//         eprintln!("{}", console_style.apply_to(&args.required.0));
//
//         Command::new("sh")
//             .args(["-c", &args.required.0])
//             .spawn()
//             .map_err(BeaverRubyError::from)
//     } else {
//         let cmd = args.required.0;
//
//         let cmd = if std::fs::exists(&cmd).unwrap_or(false) {
//             // local path to a command
//             PathBuf::from(cmd)
//         } else {
//             // command name (not path)
//             let Some(paths) = utils::path() else {
//                 return Err(BeaverRubyError::NoPATH.into());
//             };
//             let pathext = utils::pathext();
//             let Some(cmd) = utils::which(&cmd, paths.iter(), pathext.as_ref().map(|v| v.as_slice())) else {
//                 return Err(BeaverRubyError::NoCommand(cmd).into());
//             };
//
//             cmd
//         };
//
//         let splat = args.splat.into_iter();
//         let args = splat.map(|v| v.to_string()).collect::<Vec<_>>();
//
//         let cmd_str = cmd.to_string_lossy().to_string()
//             + args.iter()
//                 .map(|v| format!("\"{v}\""))
//                 .fold(String::new(), |acc, v| acc + " " + v.as_str()).as_str();
//         eprintln!("{}", console_style.apply_to(cmd_str));
//
//         Command::new(cmd)
//             .args(args)
//             .spawn()
//             .map_err(BeaverRubyError::from)
//     }?;
//
//     let exit_status = process.wait().map_err(BeaverRubyError::from)?;
//
//     if exit_status.success() {
//         Ok(())
//     } else {
//         Err(BeaverRubyError::ShExitFailure(exit_status, args.splat.to_string()).into())
//     }
// }
//
// fn split_args(ruby: &magnus::Ruby, args: String) -> Result<magnus::RArray, magnus::Error> {
//     match shlex::split(&args) {
//         Some(args) => Ok(ruby.ary_from_vec(args)),
//         None => Err(BeaverRubyError::ErroneousSplitArgsInput(args).into())
//     }
// }
//
// fn which(ruby: &magnus::Ruby, prog: String) -> Result<Option<magnus::RString>, magnus::Error> {
//     let Some(paths) = utils::path() else {
//         return Err(BeaverRubyError::NoPATH.into());
//     };
//     let pathext = utils::pathext();
//     let Some(cmdpath) = utils::which(&prog, paths.iter(), pathext.as_ref().map(|v| v.as_slice())) else {
//         return Ok(None);
//     };
//     return cmdpath.to_str()
//         .map(|str| Some(ruby.str_new(&str)))
//         .ok_or_else(|| BeaverRubyError::from(BeaverError::NonUTF8OsStr(cmdpath.into_os_string())).into());
// }

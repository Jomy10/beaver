use std::collections::HashMap;

use crate::BeaverRubyError;

pub struct Args<'a> {
    function_name: &'a str,
    args: HashMap<&'a str, Option<magnus::Value>>,
    aliases: HashMap<&'a str, &'a str>,
}

impl<'a> Args<'a> {
    pub fn new(function_name: &'a str) -> Self {
        Self { function_name, args: HashMap::new(), aliases: HashMap::new() }
    }

    pub fn with_arg(mut self, arg: &'a str) -> Self {
        let prev = self.args.insert(arg, None);
        assert!(prev.is_none());
        self
    }

    pub fn with_alias(mut self, alias: &'a str, arg: &'a str) -> Self {
        let prev = self.aliases.insert(alias, arg);
        assert!(prev.is_none());
        self
    }

    pub fn set(&mut self, name: &str, value: magnus::Value) -> Result<(), BeaverRubyError> {
        let Some(val) = self.args.get_mut(name) else {
            if let Some(arg_name) = self.aliases.get(name) {
                return self.set(*arg_name, value);
            }
            return Err(BeaverRubyError::UnknownArg { arg_name: name.to_string(), function_name: self.function_name.to_string() });
        };

        if val.is_some() {
            return Err(BeaverRubyError::DuplicateArg(name.to_string()));
        }

        *val = Some(value);

        Ok(())
    }

    pub fn parsed_from_hash(mut self, args: magnus::RHash) -> Result<Self, BeaverRubyError> {
        args.foreach(|key: magnus::Symbol, value: magnus::Value| {
            self.set(key.name()?.as_ref(), value)?;
            Ok(magnus::r_hash::ForEach::Continue)
        })?;
        Ok(self)
    }

    pub fn get_mapped<T, E: From<BeaverRubyError>>(&self, name: &str, map_fn: impl FnOnce(magnus::Value) -> Result<T, E>) -> Result<Option<T>, E> {
        let Some(val) = self.args.get(name) else {
            if let Some(arg_name) = self.aliases.get(name) {
                return self.get_mapped(*arg_name, map_fn);
            }

            return Err(BeaverRubyError::UnknownArg { arg_name: name.to_string(), function_name: self.function_name.to_string() }.into());
        };

        if let Some(arg_name) = self.aliases.get(name) {
            return self.get_mapped(*arg_name, map_fn);
        }

        let Some(val) = val else {
            // Argument not set
            return Ok(None);
        };

        map_fn(*val)
            .map(Some)
            .map_err(|err| err.into())
    }

    #[allow(unused)]
    pub fn get_mapped_required<T, E: From<BeaverRubyError>>(&self, name: &str, map_fn: impl FnOnce(magnus::Value) -> Result<T, E>) -> Result<T, E> {
        match self.get_mapped(name, map_fn)? {
            Some(v) => Ok(v),
            None => Err(BeaverRubyError::RequiredArgNotPresent { arg_name: name.to_string(), function_name: self.function_name.to_string() }.into())
        }
    }

    pub fn get<T: TryFrom<magnus::Value>>(&self, name: &str) -> Result<Option<T>, T::Error>
        where T::Error: From<BeaverRubyError>
    {
        self.get_mapped::<T, T::Error>(name, T::try_from)
//         let Some(val) = self.args.get(name) else {
//             return Err(BeaverRubyError::UnknownArg { arg_name: name.to_string(), function_name: self.function_name.to_string() }.into());
//         };
//
//         if let Some(arg_name) = self.aliases.get(name) {
//             return self.get(*arg_name);
//         }
//
//         let Some(val) = val else {
//             // Argument not set
//             return Ok(None);
//         };
//
//         Ok(Some(T::try_from(*val)?))
    }

    pub fn get_required<T: TryFrom<magnus::Value>>(&self, name: &str) -> Result<T, T::Error>
        where T::Error: From<BeaverRubyError>
    {
        let val = self.get::<T>(name)?;

        match val {
            Some(v) => Ok(v),
            None => Err(BeaverRubyError::RequiredArgNotPresent { arg_name: name.to_string(), function_name: self.function_name.to_string() }.into())
        }
    }
}

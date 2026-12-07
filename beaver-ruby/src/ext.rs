use std::borrow::Cow;
use std::marker::PhantomData;
use std::ops::Deref;

use boar::{Boas, BoasStr};
use camino::{Utf8Path, Utf8PathBuf};
use magnus::try_convert::TryConvertOwned;
use magnus::value::ReprValue;
use utils::path::IntoUtf8PathBuf;

use crate::BeaverRubyError;

pub enum StringOrSymbol {
    String(magnus::RString),
    Symbol(magnus::Symbol),
}

impl TryFrom<magnus::Value> for StringOrSymbol {
    type Error = BeaverRubyError;

    fn try_from(value: magnus::Value) -> Result<Self, Self::Error> {
        if let Some(str) = magnus::RString::from_value(value) {
            Ok(StringOrSymbol::String(str))
        } else if let Some(sym) = magnus::Symbol::from_value(value) {
            Ok(StringOrSymbol::Symbol(sym))
        } else {
            Err(BeaverRubyError::TryFromError(
                value.inspect(),
                "String or Symbol".into()
            ))
        }
    }
}

impl magnus::TryConvert for StringOrSymbol {
    fn try_convert(val: magnus::Value) -> Result<Self, magnus::Error> {
        Self::try_from(val).map_err(Into::into)
    }
}

unsafe impl TryConvertOwned for StringOrSymbol {}

impl StringOrSymbol {
    pub(crate) fn as_cow(&self) -> Result<Cow<'_, str>, BeaverRubyError> {
        Ok(match self {
            StringOrSymbol::String(rstring) => Cow::Borrowed(unsafe { rstring.as_str()? }),
            StringOrSymbol::Symbol(symbol) => symbol.name()?,
        })
    }

    pub(crate) fn into_static_cow(self) -> Result<Cow<'static, str>, BeaverRubyError> {
        TryInto::try_into(self)
    }
}

impl ToString for StringOrSymbol {
    fn to_string(&self) -> String {
        match self {
            StringOrSymbol::String(rstring) => rstring.to_string(),
            StringOrSymbol::Symbol(symbol) => symbol.to_string(),
        }
    }
}

impl Into<String> for StringOrSymbol {
    fn into(self) -> String {
        self.to_string()
    }
}

impl TryInto<Cow<'static, str>> for StringOrSymbol {
    type Error = BeaverRubyError;

    fn try_into(self) -> Result<Cow<'static, str>, Self::Error> {
        Ok(match self {
            StringOrSymbol::String(rstring) => Cow::Owned(rstring.to_string()?),
            StringOrSymbol::Symbol(symbol) => symbol.name()?,
        })
    }
}

impl TryInto<BoasStr<'static>> for StringOrSymbol {
    type Error = BeaverRubyError;

    fn try_into(self) -> Result<BoasStr<'static>, Self::Error> {
        Ok(match self {
            StringOrSymbol::String(rstring) => Boas::Owned(rstring.to_string()?),
            StringOrSymbol::Symbol(symbol) => match symbol.name()? {
                Cow::Borrowed(v) => Boas::Static(v),
                Cow::Owned(v) => Boas::Owned(v),
            },
        })
    }
}

#[allow(unused)]
pub enum PathOrURL {
    PathBuf(Utf8PathBuf),
    Git(url::Url),
    Web(url::Url),
}

impl TryFrom<magnus::Value> for PathOrURL {
    type Error = BeaverRubyError;

    fn try_from(value: magnus::Value) -> Result<Self, Self::Error> {
        if let Some(str) = magnus::RString::from_value(value) {
            // SAFETY: we are immediately copying the string, so the ruby value will
            // not get dropped before we're finished
            let str = unsafe { str.as_str()? };

            if let Some(url) = str.strip_prefix("git:") {
                let url = if url.starts_with("git@") {
                    Cow::Owned(format!("ssh://{url}"))
                } else {
                    Cow::Borrowed(url)
                };
                Ok(PathOrURL::Git(url::Url::parse(&url).map_err(|err| BeaverRubyError::UrlParseError(value.inspect(), err))?))
            } else {
                let url = match url::Url::parse(str) {
                    Ok(url) => url,
                    Err(url::ParseError::RelativeUrlWithoutBase) => {
                        let ruby = magnus::Ruby::get()?;
                        let script_dir: magnus::RString = ruby.module_kernel().funcall("__dir__", ())?;
                        let script_dir = Utf8Path::new(unsafe { script_dir.as_str()? });
                        let path = script_dir.join(str).canonicalize()
                            .map_err(|err| BeaverRubyError::io(err, format!("while canonicalizing path to {}", str)))?
                            .into_utf8_path_buf().unwrap();
                        return Ok(PathOrURL::PathBuf(path));
                    },
                    Err(err) => Err(BeaverRubyError::UrlParseError(value.inspect(), err))?
                };
                if url.scheme() == "file" {
                    Ok(PathOrURL::PathBuf(Utf8PathBuf::from(str)))
                } else {
                    Ok(PathOrURL::Web(url))
                }
            }
            // return Ok(PathOrURL::PathBuf(Utf8PathBuf::from(unsafe { str.as_str()? })));
        } else if value.respond_to("to_path", false)? {
            let path: magnus::Value = value.funcall("to_path", ())?;
            let s: magnus::RString = path.funcall("to_s", ())?;
            // SAFETY: see above
            Ok(PathOrURL::PathBuf(Utf8PathBuf::from(unsafe { s.as_str()? })))
        } else if value.respond_to("scheme", false)? && value.respond_to("to_s", false)? {
            let scheme = value.funcall("scheme", ())?;
            let scheme_rstr = magnus::RString::from_value(scheme);
            let scheme = scheme_rstr.as_ref()
                .map(|v| unsafe { v.as_str() }.map(Cow::Borrowed)).transpose()?
                .unwrap_or_else(|| Cow::Owned(scheme.to_string()));
            let url = unsafe { value.to_s()? };
            if scheme == "file" {
                Ok(PathOrURL::PathBuf(Utf8PathBuf::from(url.as_ref())))
            } else {
                Ok(PathOrURL::Web(url::Url::parse(&url).map_err(|err| BeaverRubyError::UrlParseError(value.inspect(), err))?))
            }
        } else {
            Err(BeaverRubyError::TryFromError(value.inspect(), "String, Pathname or URI (path or url)".into()))
        }
    }
}

pub struct Path(Utf8PathBuf);

impl TryFrom<magnus::Value> for Path {
    type Error = BeaverRubyError;

    fn try_from(value: magnus::Value) -> Result<Self, Self::Error> {
        if let Some(str) = magnus::RString::from_value(value) {
            // SAFETY: we are immediately copying the string, so the ruby value will
            // not get dropped before we're finished
            return Ok(Path(Utf8PathBuf::from(unsafe { str.as_str()? })));
        } else if value.respond_to("to_path", false)? {
            let path: magnus::Value = value.funcall("to_path", ())?;
            let s: magnus::RString = path.funcall("to_s", ())?;
            // SAFETY: see above
            return Ok(Path(Utf8PathBuf::from(unsafe { s.as_str()? })));
        }

        return Err(BeaverRubyError::TryFromError(value.inspect(), "String or Pathname (path or url)".into()))
    }
}

impl Deref for Path {
    type Target = Utf8Path;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl Into<Utf8PathBuf> for Path {
    fn into(self) -> Utf8PathBuf {
        self.0
    }
}

pub struct Version(beaver::target::params::Version);

impl TryFrom<magnus::Value> for Version {
    type Error = BeaverRubyError;

    fn try_from(value: magnus::Value) -> Result<Self, Self::Error> {
        type V = beaver::target::params::Version;

        if let Some(str) = magnus::RString::from_value(value) {
            Ok(Version(V::parse(Cow::Borrowed(unsafe { str.as_str()? }))))
        } else if let Some(int) = magnus::Integer::from_value(value) {
            Ok(Version(V::parse(unsafe { int.to_s()? })))
        //     Ok(Version(V::Integer(int.to_u64()?)))
        } else {
            Err(BeaverRubyError::TryFromError(value.inspect(), "String or Integer".into()))
        }
    }
}

impl Into<beaver::target::params::Version> for Version {
    fn into(self) -> beaver::target::params::Version {
        self.0
    }
}

pub struct Str(magnus::RString);

impl TryFrom<magnus::Value> for Str {
    type Error = BeaverRubyError;

    fn try_from(value: magnus::Value) -> Result<Self, Self::Error> {
        if let Some(str) = magnus::RString::from_value(value) {
            Ok(Str(str))
        } else {
            Err(BeaverRubyError::TryFromError(value.inspect(), "String".into()))
        }
    }
}

impl TryFrom<Str> for String {
    type Error = BeaverRubyError;

    fn try_from(value: Str) -> Result<Self, Self::Error> {
        value.0.to_string().map_err(Into::into)
    }
}

impl Str {
    pub fn as_str(&self) -> Result<&str, BeaverRubyError> {
        Ok(unsafe { self.0.as_str()? })
    }
}

pub struct Url(url::Url);

impl TryFrom<magnus::Value> for Url {
    type Error = BeaverRubyError;

    fn try_from(value: magnus::Value) -> Result<Self, Self::Error> {
        Str::try_from(value)
            .and_then(|str| url::Url::parse(str.as_str()?).map_err(|err| BeaverRubyError::UrlParseError(value.inspect(), err)))
            .map(Url)
    }
}

impl Into<url::Url> for Url {
    fn into(self) -> url::Url {
        self.0
    }
}

pub struct Language(beaver::target::params::Language);

impl TryFrom<magnus::Value> for Language {
    type Error = BeaverRubyError;

    fn try_from(value: magnus::Value) -> Result<Self, Self::Error> {
        type L = beaver::target::params::Language;
        StringOrSymbol::try_from(value)
            .and_then(|s| L::parse(&s.as_cow()?).ok_or_else(|| BeaverRubyError::ParseError(value.inspect(), "Language".into())))
            .map(|lang| Language(lang))
    }
}

impl Into<beaver::target::params::Language> for Language {
    fn into(self) -> beaver::target::params::Language {
        self.0
    }
}

pub struct Iter<T, O>(magnus::Enumerator, PhantomData<T>, PhantomData<O>);

impl <T, O> TryFrom<magnus::Value> for Iter<T, O>
    where T: TryFrom<magnus::Value>,
            T::Error: Into<BeaverRubyError>,
            O: TryFrom<T>,
            <O as TryFrom<T>>::Error: Into<BeaverRubyError>
{
    type Error = BeaverRubyError;

    fn try_from(value: magnus::Value) -> Result<Self, Self::Error> {
        if value.respond_to("to_enum", false)? {
            let iter = magnus::Enumerator::from_value(value.funcall("to_enum", ())?).unwrap();
            Ok(Iter(iter, PhantomData::default(), PhantomData::default()))
            // convert_iter(iter)
        } else {
            Err(BeaverRubyError::TryFromError(value.inspect(), "Enumerator".into()))
        }
    }
}

impl<T, O> IntoIterator for Iter<T, O>
    where T: TryFrom<magnus::Value>,
        T::Error: Into<BeaverRubyError>,
        O: TryFrom<T>,
        <O as TryFrom<T>>::Error: Into<BeaverRubyError>
{
    type Item = Result<O, BeaverRubyError>;

    type IntoIter = ConvertIter<T, O, BeaverRubyError, magnus::Enumerator>;

    fn into_iter(self) -> Self::IntoIter {
        convert_iter(self.0.into_iter())
    }
}

pub struct Array<T, O>(Vec<O>, PhantomData<T>);

impl<T, O> TryFrom<magnus::Value> for Array<T, O>
    where T: TryFrom<magnus::Value>,
          T::Error: Into<BeaverRubyError>,
          O: TryFrom<T>,
          <O as TryFrom<T>>::Error: Into<BeaverRubyError>
{
    type Error = BeaverRubyError;

    fn try_from(value: magnus::Value) -> Result<Self, Self::Error> {
        let Some(arr) = magnus::RArray::from_value(value) else {
            if value.respond_to("to_enum", false)? {
                return Iter::<T, O>::try_from(value)?
                    .into_iter()
                    .collect::<Result<Vec<O>, BeaverRubyError>>()
                    .map(|v| Array(v, PhantomData::default()));
            } else {
                return Err(BeaverRubyError::TryFromError(value.inspect(), "Array".into()));
            }
        };

        collect_arr(arr.into_iter())
            .map(|v| Array(v, PhantomData::default()))
    }
}

fn collect_arr<T, O, E>(iter: impl Iterator<Item = magnus::Value>) -> Result<Vec<O>, E>
    where T: TryFrom<magnus::Value>,
          T::Error: Into<E>,
          O: TryFrom<T>,
          <O as TryFrom<T>>::Error: Into<E>,
          E: From<magnus::Error>
{
    convert_iter(iter.map(|v| Ok(v))).collect::<Result<Vec<O>, E>>()
}

type ConvertIter<T, O, E, I> = std::iter::Map<
    std::iter::Map<I, fn(Result<magnus::Value, magnus::Error>) -> Result<T, E>>,
    fn(Result<T, E>) -> Result<O, E>
>;

fn convert_iter<T, O, E, I>(iter: I) ->  ConvertIter<T, O, E, I>
    where I: Iterator<Item = Result<magnus::Value, magnus::Error>>,
          T: TryFrom<magnus::Value>,
          T::Error: Into<E>,
          O: TryFrom<T>,
          <O as TryFrom<T>>::Error: Into<E>,
          E: From<magnus::Error>
{ // impl Iterator<Item = Result<O, E>>
    let t_from: fn(Result<magnus::Value, magnus::Error>) -> Result<T, E> = |res| {
        res.map_err(Into::into)
            .and_then(|val| T::try_from(val).map_err(Into::into))
    };
    let m: fn(Result<T, E>) -> Result<O, E> = |res| {
        res.map_err(Into::<E>::into)
            .and_then(|t| O::try_from(t).map_err(Into::<E>::into))
    };
    iter.map(t_from).map(m)
}

impl<T, O> Into<Vec<O>> for Array<T, O> {
    fn into(self) -> Vec<O> {
        self.0
    }
}

pub struct FlagsDefaultPrivate(beaver::target::params::Flags);
pub struct FlagsDefaultPublic(beaver::target::params::Flags);

impl TryFrom<magnus::Value> for FlagsDefaultPrivate {
    type Error = BeaverRubyError;

    fn try_from(value: magnus::Value) -> Result<Self, Self::Error> {
        parse_flags(value, true).map(|v| FlagsDefaultPrivate(v))
    }
}

impl TryFrom<magnus::Value> for FlagsDefaultPublic {
    type Error = BeaverRubyError;

    fn try_from(value: magnus::Value) -> Result<Self, Self::Error> {
        parse_flags(value, false).map(|v| FlagsDefaultPublic(v))
    }
}

fn parse_flags(value: magnus::Value, private_is_default: bool) -> Result<beaver::target::params::Flags, BeaverRubyError> {
    type F = beaver::target::params::Flags;

    if let Some(flag) = parse_string_or_vec_to_vec(value)? {
        return Ok(if private_is_default {
            F::new(Vec::new(), flag)
        } else {
            F::new(flag, Vec::new())
        });
    } else if let Some(hash) = magnus::RHash::from_value(value) {
        let mut public: Option<Vec<String>> = None;
        let mut private: Option<Vec<String>> = None;
        hash.foreach::<_, magnus::Symbol, magnus::Value>(|k, v| match k.name()?.as_ref() {
            "public" => {
                public = parse_string_or_vec_to_vec(v)?;
                Ok(magnus::r_hash::ForEach::Continue)
            },
            "private" => {
                private = parse_string_or_vec_to_vec(v)?;
                Ok(magnus::r_hash::ForEach::Continue)
            },
            k => Err(BeaverRubyError::InvalidKeyForFlags(k.to_string()).into())
        })?;
        return Ok(F::new(public.unwrap_or_default(), private.unwrap_or_default()));
    } else if value.is_nil() {
        return Ok(F::new(Vec::new(), Vec::new()));
    }

    let has_public = value.respond_to("public", false)?;
    let has_private = value.respond_to("private", false)?;

    let public = if has_public {
        let v = value.funcall("public", ())?;
        match parse_string_or_vec_to_vec(v)? {
            Some(v) => v,
            None => return Err(BeaverRubyError::TryFromError(v.inspect(), "String, Array or nil".into()))
        }
    } else {
        Vec::new()
    };

    let private = if has_private {
        let v = value.funcall("private", ())?;
        match parse_string_or_vec_to_vec(v)? {
            Some(v) => v,
            None => return Err(BeaverRubyError::TryFromError(v.inspect(), "String, Array or nil".into())),
        }
    } else {
        Vec::new()
    };

    Ok(F::new(public, private))
}

impl Into<beaver::target::params::Flags> for FlagsDefaultPrivate {
    fn into(self) -> beaver::target::params::Flags {
        self.0
    }
}

impl Into<beaver::target::params::Flags> for FlagsDefaultPublic {
    fn into(self) -> beaver::target::params::Flags {
        self.0
    }
}

pub struct StringOrArray(Vec<String>);

impl TryFrom<magnus::Value> for StringOrArray {
    type Error = BeaverRubyError;

    fn try_from(value: magnus::Value) -> Result<Self, Self::Error> {
        parse_string_or_vec_to_vec(value)?
            .ok_or_else(|| BeaverRubyError::TryFromError(value.inspect(), "String or Array".into()))
            .map(StringOrArray)
    }
}

impl Into<Vec<String>> for StringOrArray {
    fn into(self) -> Vec<String> {
        self.0
    }
}

fn parse_string_or_vec_to_vec(value: magnus::Value) -> Result<Option<Vec<String>>, BeaverRubyError> {
    Ok(if let Some(str) = magnus::RString::from_value(value) {
        Some(vec![str.to_string()?])
    } else if magnus::RArray::from_value(value).is_some() {
        Some(Array::<Str, String>::try_from(value)?.into())
    } else {
        None
    })
}

pub struct Boolean(bool);

impl TryFrom<magnus::Value> for Boolean {
    type Error = BeaverRubyError;

    fn try_from(value: magnus::Value) -> Result<Self, Self::Error> {
        Ok(Boolean(value.to_bool()))
    }
}

impl Into<bool> for Boolean {
    fn into(self) -> bool {
        self.0
    }
}

use std::borrow::Cow;

#[derive(Debug, Clone, PartialEq)]
pub enum Version {
    Any(String),
    Semver(semver::Version),
    Integer(i32)
}

impl Version {
    pub fn parse<'a>(s: Cow<'a, str>) -> Self {
        match semver::Version::parse(s.as_ref()) {
            Ok(semver) => Self::Semver(semver),
            Err(_) => Self::Any(s.into_owned())
        }
    }
}

#[derive(Debug, Clone)]
pub struct VersionReq(semver::VersionReq);

impl VersionReq {
    pub fn parse(s: &str) -> crate::Result<Self> {
        semver::VersionReq::parse(s)
            .map(Self)
            .map_err(Into::into)
    }
}

impl std::fmt::Display for VersionReq {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

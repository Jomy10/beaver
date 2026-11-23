use std::sync::Arc;

#[derive(Debug, Default)]
pub struct Flags {
    pub(crate) public: Vec<String>,
    pub(crate) private: Vec<String>,
}

impl Flags {
    pub fn new(public: Vec<String>, private: Vec<String>) -> Flags {
        Flags { public, private }
    }

    pub(crate) fn iter<'a>(&'a self) -> impl Iterator<Item = &'a str> {
        self.public.iter().chain(self.private.iter())
            .map(|v| v.as_str())
    }
}

pub(crate) trait IntoPublicFlags: Send + Sync {
    fn iter<'a>(&'a self) -> Box<dyn Iterator<Item = &'a str> + 'a>;
}

impl IntoPublicFlags for Flags {
    fn iter<'a>(&'a self) -> Box<dyn Iterator<Item = &'a str> + 'a> {
        Box::new(self.public.iter().map(|s| s.as_str()))
    }
}

impl IntoPublicFlags for Arc<Flags> {
    fn iter<'a>(&'a self) -> Box<dyn Iterator<Item = &'a str> + 'a> {
        IntoPublicFlags::iter(&**self)
    }
}

pub(crate) struct CflagsAndHeaders {
    pub cflags: Arc<Flags>,
    pub headers: Vec<String>,
}

impl IntoPublicFlags for CflagsAndHeaders {
    fn iter<'a>(&'a self) -> Box<dyn Iterator<Item = &'a str> + 'a> {
        Box::new(self.cflags.public.iter().map(|s| s.as_str())
            .chain(self.headers.iter().map(|s| s.as_str()))
        )
    }
}

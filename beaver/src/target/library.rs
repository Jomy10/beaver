use crate::target::params::{CStd, CxxStd, IntoPublicFlags};

pub struct Library {
    pub(crate) cflags: Box<dyn IntoPublicFlags>,
    pub(crate) linker_flags: Box<dyn IntoPublicFlags>,
    pub(crate) min_cstd: Option<CStd>,
    pub(crate) min_cxxstd: Option<CxxStd>,
    /// The header is generated, meaning that objects of dependants canot be
    /// built before this target is created. True means maybe
    pub(crate) generates_header: bool,
}

impl std::fmt::Debug for Library {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Library")
            .field("cflags", &self.cflags.iter_flags().collect::<Vec<&str>>())
            .field("linker_flags", &self.linker_flags.iter_flags().collect::<Vec<&str>>())
            .field("min_cstd", &self.min_cstd)
            .field("min_cxxstd", &self.min_cxxstd)
            .finish()
    }
}

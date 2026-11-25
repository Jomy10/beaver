use dashmap::DashMap;
use log::*;
use utils::sync::OnceTake;

use crate::BeaverError;

pub type Command = Box<dyn FnOnce() -> Result<(), Box<dyn std::error::Error + Send + Sync>> + Send>;

pub(crate) struct Commands(pub DashMap<String, OnceTake<Command>>);

impl Commands {
    pub fn new() -> Self {
        Self(DashMap::new())
    }

    pub fn call(&self, cmd_name: &str) -> crate::Result<()> {
        trace!("Calling command {cmd_name}");

        let Some(cmd) = self.0.get(cmd_name) else {
            return Err(BeaverError::NoCommand(cmd_name.to_string()));
        };

        let Some(cmd) = cmd.take() else {
            return Err(BeaverError::CommandAlreadyCalled(cmd_name.to_string()));
        };

        cmd().map_err(|err| BeaverError::CommandError(cmd_name.to_string(), err))
    }

    pub fn add(&self, name: &str, command: Command) {
        if self.0.insert(name.to_string(), OnceTake::new(command)).is_some() {
            warn!("Overriding command definition for {}", name);
        }
    }

    pub fn available(&self) -> impl Iterator<Item = String> {
        self.0.iter().map(|v| v.key().to_string())
    }
}

impl std::fmt::Debug for Commands {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_fmt(format_args!("Commands({} commands)", self.0.len()))
    }
}

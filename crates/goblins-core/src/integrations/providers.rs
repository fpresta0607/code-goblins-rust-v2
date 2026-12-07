//! Admission boundaries for agent protocols and execution locations.
//! A catalog profile can describe a target before a dispatcher is installed.
use super::{DriverSupport, EnvironmentBackend, HarnessProfile};

/// The protocol driver determines which harness profiles it can serve.
pub trait HarnessProvider {
    fn accepts(&self, profile: &HarnessProfile) -> bool;
}

impl HarnessProvider for DriverSupport {
    fn accepts(&self, profile: &HarnessProfile) -> bool {
        self.vendor == profile.vendor && self.protocol == profile.protocol
    }
}

/// Server-owned admission. Only an installed dispatcher implements this trait.
pub trait ExecutionProvider {
    fn accepts_backend(&self, backend: EnvironmentBackend) -> bool;
}

pub struct LocalHerdrProvider;

impl ExecutionProvider for LocalHerdrProvider {
    fn accepts_backend(&self, backend: EnvironmentBackend) -> bool {
        backend == EnvironmentBackend::LocalHerdr
    }
}

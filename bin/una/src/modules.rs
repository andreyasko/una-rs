use std::sync::Arc;

use una_kernel::Module;

/// Every module compiled into this binary, in registration order. Sites
/// enable or disable the optional ones at runtime.
pub fn all() -> Vec<Arc<dyn Module>> {
    una_server::standard_modules()
}

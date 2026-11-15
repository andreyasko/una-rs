use std::sync::Arc;

use una_kernel::Module;

/// Every module this site runs, in registration order: una-rs's standard
/// modules and then the site's own, each after the modules it depends on.
/// The optional ones are turned on and off at runtime, not left out here.
pub fn all() -> Vec<Arc<dyn Module>> {
    let mut modules = una_server::standard_modules();
    modules.push(Arc::new(hello::HelloModule));
    modules
}

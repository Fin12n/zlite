/// UI-agnostic repaint notifier so Tokio workers can wake the UI without
/// depending on the GUI module.
#[derive(Clone)]
pub struct RepaintWakeup(pub std::sync::Arc<dyn Fn() + Send + Sync>);

impl RepaintWakeup {
    pub fn new<F: Fn() + Send + Sync + 'static>(f: F) -> Self {
        Self(std::sync::Arc::new(f))
    }

    pub fn request_repaint(&self) {
        (self.0)();
    }
}

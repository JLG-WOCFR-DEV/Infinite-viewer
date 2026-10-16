pub mod clipboard;

pub trait PlatformIntegration: Send + Sync {
    fn request_redraw(&self);
    fn announce_accessibility_focus(&self, label: &str);
}

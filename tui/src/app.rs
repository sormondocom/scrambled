//! Application state machine, independent of rendering. `ui.rs` reads
//! this to draw; `main.rs`'s event loop mutates it via `handle_key`
//! and drives the actual erase/verify work in `run_queue`.

use std::collections::HashSet;

use scrambled_core::{BlockDevice, DeviceInfo, EraseCapabilities, WipeMethod};
use scrambled_hal::platform;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    DeviceList,
    MethodSelect,
    Confirm,
    Progress,
    Result,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Preparing,
    Erasing,
    Verifying,
}

impl Phase {
    pub fn label(self) -> &'static str {
        match self {
            Phase::Preparing => "removing hidden areas (HPA/DCO)",
            Phase::Erasing => "erasing",
            Phase::Verifying => "verifying",
        }
    }
}

pub struct DeviceResult {
    pub device: DeviceInfo,
    pub erased: bool,
    pub verified: bool,
    pub error: Option<String>,
}

pub struct App {
    pub screen: Screen,
    pub devices: Vec<DeviceInfo>,
    pub device_cursor: usize,
    pub selected: HashSet<usize>,
    pub methods: Vec<(String, WipeMethod)>,
    pub method_cursor: usize,
    pub chosen_method: Option<WipeMethod>,
    pub confirm_error: Option<String>,
    pub queue: Vec<DeviceInfo>,
    pub current: usize,
    pub current_phase: Phase,
    pub current_progress: f32,
    pub results: Vec<DeviceResult>,
    pub status: Option<String>,
    pub should_quit: bool,
}

impl App {
    pub fn new() -> Self {
        let mut app = Self {
            screen: Screen::DeviceList,
            devices: Vec::new(),
            device_cursor: 0,
            selected: HashSet::new(),
            methods: Vec::new(),
            method_cursor: 0,
            chosen_method: None,
            confirm_error: None,
            queue: Vec::new(),
            current: 0,
            current_phase: Phase::Preparing,
            current_progress: 0.0,
            results: Vec::new(),
            status: None,
            should_quit: false,
        };
        app.refresh_devices();
        app
    }

    pub fn refresh_devices(&mut self) {
        match platform::enumerate_devices() {
            Ok(devices) => {
                self.status = if devices.is_empty() {
                    Some(
                        "no devices found - on Windows this almost always means not elevated"
                            .into(),
                    )
                } else {
                    None
                };
                self.devices = devices;
            }
            Err(e) => {
                self.devices.clear();
                self.status = Some(format!("enumerate_devices failed: {e}"));
            }
        }
        self.device_cursor = 0;
        self.selected.clear();
    }

    pub fn selected_devices(&self) -> Vec<DeviceInfo> {
        let mut indices: Vec<usize> = self.selected.iter().copied().collect();
        indices.sort_unstable();
        indices
            .into_iter()
            .map(|i| self.devices[i].clone())
            .collect()
    }

    fn enter_method_select(&mut self) {
        let devices = self.selected_devices();
        self.methods = available_methods(&devices);
        self.method_cursor = 0;
        self.screen = Screen::MethodSelect;
    }

    fn enter_confirm(&mut self) {
        let Some((_, method)) = self.methods.get(self.method_cursor) else {
            return;
        };
        self.chosen_method = Some(method.clone());
        let devices = self.selected_devices();
        self.confirm_error = if devices.iter().any(|d| d.is_boot_device) {
            Some("refusing: a selected device is the active boot device".into())
        } else {
            None
        };
        self.screen = Screen::Confirm;
    }

    pub fn handle_key(&mut self, key: crossterm::event::KeyCode) {
        use crossterm::event::KeyCode;
        match self.screen {
            Screen::DeviceList => match key {
                KeyCode::Char('q') | KeyCode::Esc => self.should_quit = true,
                KeyCode::Up | KeyCode::Char('k') => {
                    self.device_cursor = self.device_cursor.saturating_sub(1);
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    if self.device_cursor + 1 < self.devices.len() {
                        self.device_cursor += 1;
                    }
                }
                KeyCode::Char(' ') => {
                    if !self.devices.is_empty() && !self.selected.remove(&self.device_cursor) {
                        self.selected.insert(self.device_cursor);
                    }
                }
                KeyCode::Char('r') => self.refresh_devices(),
                KeyCode::Enter => {
                    if !self.selected.is_empty() {
                        self.enter_method_select();
                    }
                }
                _ => {}
            },
            Screen::MethodSelect => match key {
                KeyCode::Char('q') | KeyCode::Esc => self.screen = Screen::DeviceList,
                KeyCode::Up | KeyCode::Char('k') => {
                    self.method_cursor = self.method_cursor.saturating_sub(1);
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    if self.method_cursor + 1 < self.methods.len() {
                        self.method_cursor += 1;
                    }
                }
                KeyCode::Enter => {
                    if !self.methods.is_empty() {
                        self.enter_confirm();
                    }
                }
                _ => {}
            },
            Screen::Confirm => match key {
                KeyCode::Char('n') | KeyCode::Esc => self.screen = Screen::MethodSelect,
                KeyCode::Char('y') => {
                    if self.confirm_error.is_none() {
                        self.queue = self.selected_devices();
                        self.current = 0;
                        self.results.clear();
                        self.screen = Screen::Progress;
                    }
                }
                _ => {}
            },
            // Processing runs synchronously in `run_queue` as soon as this
            // screen is entered; no input is handled while it's showing.
            Screen::Progress => {}
            Screen::Result => match key {
                KeyCode::Char('q') | KeyCode::Esc => self.should_quit = true,
                _ => {
                    self.refresh_devices();
                    self.screen = Screen::DeviceList;
                }
            },
        }
    }
}

/// Software overwrite methods are always offered. A firmware method is
/// offered only when *every* selected device's queried capabilities
/// support it (best-effort: a device whose `capabilities()` call fails
/// is treated as not supporting any firmware method, not as an error -
/// the user can still erase it with a software method).
fn available_methods(devices: &[DeviceInfo]) -> Vec<(String, WipeMethod)> {
    let mut methods = vec![
        ("Zero (single pass)".to_string(), WipeMethod::SinglePassZero),
        (
            "Random (single pass)".to_string(),
            WipeMethod::SinglePassRandom,
        ),
        ("DoD 5220.22-M (3-pass)".to_string(), WipeMethod::Dod3Pass),
        (
            "DoD 5220.22-M ECE (7-pass)".to_string(),
            WipeMethod::Dod7Pass,
        ),
    ];

    let caps: Vec<Option<EraseCapabilities>> = devices
        .iter()
        .map(|d| platform::Device::open(d.clone()).capabilities().ok())
        .collect();

    let all_support = |f: fn(&EraseCapabilities) -> bool| {
        !caps.is_empty() && caps.iter().all(|c| c.as_ref().is_some_and(f))
    };

    if all_support(|c| c.supports_ata_secure_erase) {
        methods.push((
            "ATA Secure Erase".to_string(),
            WipeMethod::AtaSecureErase { enhanced: false },
        ));
    }
    if all_support(|c| c.supports_ata_secure_erase_enhanced) {
        methods.push((
            "ATA Secure Erase (Enhanced)".to_string(),
            WipeMethod::AtaSecureErase { enhanced: true },
        ));
    }
    if all_support(|c| c.supports_nvme_sanitize) {
        methods.push(("NVMe Sanitize".to_string(), WipeMethod::NvmeSanitize));
    }
    if all_support(|c| c.supports_nvme_crypto_erase) {
        methods.push(("Crypto Erase".to_string(), WipeMethod::CryptoErase));
    }

    methods
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::KeyCode;
    use scrambled_core::DeviceKind;

    fn fixture_device(path: &str, is_boot_device: bool) -> DeviceInfo {
        DeviceInfo {
            path: path.to_string(),
            model: "test-model".into(),
            serial: "test-serial".into(),
            kind: DeviceKind::Unknown,
            size_bytes: 1024,
            is_boot_device,
        }
    }

    fn test_app(devices: Vec<DeviceInfo>) -> App {
        App {
            screen: Screen::DeviceList,
            devices,
            device_cursor: 0,
            selected: HashSet::new(),
            methods: Vec::new(),
            method_cursor: 0,
            chosen_method: None,
            confirm_error: None,
            queue: Vec::new(),
            current: 0,
            current_phase: Phase::Preparing,
            current_progress: 0.0,
            results: Vec::new(),
            status: None,
            should_quit: false,
        }
    }

    #[test]
    fn available_methods_always_offers_software_passes() {
        let devices = vec![fixture_device("/dev/fake0", false)];
        let methods = available_methods(&devices);
        let names: Vec<&str> = methods.iter().map(|(n, _)| n.as_str()).collect();
        assert!(names.contains(&"Zero (single pass)"));
        assert!(names.contains(&"Random (single pass)"));
        assert!(names.contains(&"DoD 5220.22-M (3-pass)"));
        assert!(names.contains(&"DoD 5220.22-M ECE (7-pass)"));
    }

    #[test]
    fn available_methods_excludes_firmware_methods_when_capabilities_unknown() {
        // A fake path can never be opened, so capabilities() always
        // errors - available_methods should treat that as "doesn't
        // support any firmware method" rather than offering it anyway.
        let devices = vec![fixture_device("/dev/fake0", false)];
        let methods = available_methods(&devices);
        assert_eq!(methods.len(), 4);
    }

    #[test]
    fn space_toggles_device_selection() {
        let mut app = test_app(vec![fixture_device("/dev/fake0", false)]);
        assert!(app.selected.is_empty());
        app.handle_key(KeyCode::Char(' '));
        assert!(app.selected.contains(&0));
        app.handle_key(KeyCode::Char(' '));
        assert!(app.selected.is_empty());
    }

    #[test]
    fn enter_with_no_selection_does_nothing() {
        let mut app = test_app(vec![fixture_device("/dev/fake0", false)]);
        app.handle_key(KeyCode::Enter);
        assert_eq!(app.screen, Screen::DeviceList);
    }

    #[test]
    fn enter_with_a_selection_advances_to_method_select() {
        let mut app = test_app(vec![fixture_device("/dev/fake0", false)]);
        app.handle_key(KeyCode::Char(' '));
        app.handle_key(KeyCode::Enter);
        assert_eq!(app.screen, Screen::MethodSelect);
        assert!(!app.methods.is_empty());
    }

    #[test]
    fn confirm_refuses_a_boot_device() {
        let mut app = test_app(vec![fixture_device("/dev/fake0", true)]);
        app.handle_key(KeyCode::Char(' '));
        app.handle_key(KeyCode::Enter); // -> MethodSelect
        app.handle_key(KeyCode::Enter); // -> Confirm
        assert_eq!(app.screen, Screen::Confirm);
        assert!(app.confirm_error.is_some());

        // 'y' must not proceed while a boot device is selected.
        app.handle_key(KeyCode::Char('y'));
        assert_eq!(app.screen, Screen::Confirm);
    }

    #[test]
    fn confirm_proceeds_to_progress_for_a_non_boot_device() {
        let mut app = test_app(vec![fixture_device("/dev/fake0", false)]);
        app.handle_key(KeyCode::Char(' '));
        app.handle_key(KeyCode::Enter); // -> MethodSelect
        app.handle_key(KeyCode::Enter); // -> Confirm
        assert!(app.confirm_error.is_none());

        app.handle_key(KeyCode::Char('y'));
        assert_eq!(app.screen, Screen::Progress);
        assert_eq!(app.queue.len(), 1);
    }
}

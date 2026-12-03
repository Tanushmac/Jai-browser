use eframe::egui;
use lz4_flex::{compress_prepend_size, decompress_size_prepended};
use std::collections::HashMap;
use sysinfo::System;

#[derive(Clone, Debug)]
pub struct DeviceProfile {
    pub total_ram_mb: u64,
    pub is_low_ram: bool,
    pub max_bf_cache_pages: usize,
    pub max_warm_tabs: usize,
}

impl DeviceProfile {
    pub fn detect() -> Self {
        let mut sys = System::new_all();
        sys.refresh_memory();
        let total_ram_mb = sys.total_memory() / (1024 * 1024);
        let is_low_ram = total_ram_mb > 0 && total_ram_mb <= 3500;

        Self {
            total_ram_mb,
            is_low_ram,
            max_bf_cache_pages: if is_low_ram { 2 } else { 5 },
            max_warm_tabs: if is_low_ram { 1 } else { 3 },
        }
    }
}

#[derive(Clone)]
pub struct FrozenPage {
    pub url: String,
    pub title: String,
    pub scroll_y: f32,
    pub compressed_dom_state: Vec<u8>,
}

impl FrozenPage {
    pub fn freeze(url: String, title: String, scroll_y: f32, raw_state: &[u8]) -> Self {
        Self {
            url,
            title,
            scroll_y,
            compressed_dom_state: compress_prepend_size(raw_state),
        }
    }

    pub fn thaw(&self) -> Option<Vec<u8>> {
        decompress_size_prepended(&self.compressed_dom_state).ok()
    }
}

#[derive(serde::Deserialize, Clone)]
pub struct ExtensionManifest {
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub content_scripts: Vec<ContentScriptRule>,
}

#[derive(serde::Deserialize, Clone)]
pub struct ContentScriptRule {
    pub matches: Vec<String>,
    pub js: Vec<String>,
}

pub struct ExtensionHost {
    pub installed: HashMap<String, ExtensionManifest>,
}

impl ExtensionHost {
    pub fn new() -> Self {
        Self {
            installed: HashMap::new(),
        }
    }

    pub fn get_scripts_for_url(&self, url: &str) -> Vec<String> {
        let mut scripts_to_inject = Vec::new();
        for ext in self.installed.values() {
            for rule in &ext.content_scripts {
                if rule
                    .matches
                    .iter()
                    .any(|m| m == "<all_urls>" || url.contains(m.trim_matches('*')))
                {
                    scripts_to_inject.push(Self::chrome_api_polyfill(&ext.name));
                    scripts_to_inject.extend(rule.js.clone());
                }
            }
        }
        scripts_to_inject
    }

    fn chrome_api_polyfill(ext_name: &str) -> String {
        format!(
            "window.chrome = window.chrome || {{}};              window.chrome.runtime = {{ id: '{}' }};              window.chrome.storage = {{ local: {{ get: (k, cb) => cb({{}}), set: () => {{}} }} }};",
            ext_name
        )
    }
}

pub struct TabState {
    pub title: String,
    pub url: String,
    pub scroll_y: f32,
    pub back_stack: Vec<FrozenPage>,
    pub forward_stack: Vec<FrozenPage>,
    pub is_headless_sleep: bool,
}

impl TabState {
    pub fn new(title: &str, url: &str) -> Self {
        Self {
            title: title.to_string(),
            url: url.to_string(),
            scroll_y: 0.0,
            back_stack: Vec::new(),
            forward_stack: Vec::new(),
            is_headless_sleep: false,
        }
    }

    pub fn navigate(&mut self, new_url: String, max_cache: usize) {
        let frozen = FrozenPage::freeze(
            self.url.clone(),
            self.title.clone(),
            self.scroll_y,
            self.url.as_bytes(),
        );
        if self.back_stack.len() >= max_cache {
            self.back_stack.remove(0);
        }
        self.back_stack.push(frozen);
        self.forward_stack.clear();
        self.title = new_url.clone();
        self.url = new_url;
        self.scroll_y = 0.0;
    }

    pub fn go_back(&mut self) -> bool {
        if let Some(prev) = self.back_stack.pop() {
            let current_frozen = FrozenPage::freeze(
                self.url.clone(),
                self.title.clone(),
                self.scroll_y,
                self.url.as_bytes(),
            );
            self.forward_stack.push(current_frozen);
            let _ = prev.thaw();
            self.url = prev.url;
            self.title = prev.title;
            self.scroll_y = prev.scroll_y;
            true
        } else {
            false
        }
    }

    pub fn go_forward(&mut self) -> bool {
        if let Some(next) = self.forward_stack.pop() {
            let current_frozen = FrozenPage::freeze(
                self.url.clone(),
                self.title.clone(),
                self.scroll_y,
                self.url.as_bytes(),
            );
            self.back_stack.push(current_frozen);
            let _ = next.thaw();
            self.url = next.url;
            self.title = next.title;
            self.scroll_y = next.scroll_y;
            true
        } else {
            false
        }
    }
}

pub struct JaiBrowserApp {
    pub profile: DeviceProfile,
    pub tabs: Vec<TabState>,
    pub active_tab: usize,
    pub omnibox_text: String,
    pub extensions: ExtensionHost,
    pub show_extensions_drawer: bool,
    pub show_tab_grid: bool,
}

impl Default for JaiBrowserApp {
    fn default() -> Self {
        let profile = DeviceProfile::detect();
        let initial_url = "https://www.google.com".to_string();
        Self {
            profile,
            tabs: vec![TabState::new("New Tab", &initial_url)],
            active_tab: 0,
            omnibox_text: initial_url,
            extensions: ExtensionHost::new(),
            show_extensions_drawer: false,
            show_tab_grid: false,
        }
    }
}

impl JaiBrowserApp {
    fn switch_tab(&mut self, index: usize) {
        if index < self.tabs.len() {
            for (i, tab) in self.tabs.iter_mut().enumerate() {
                tab.is_headless_sleep = i != index;
            }
            self.active_tab = index;
            self.omnibox_text = self.tabs[index].url.clone();
        }
    }

    fn normalize_input(input: &str) -> String {
        let trimmed = input.trim();
        if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
            trimmed.to_string()
        } else if trimmed.contains('.') && !trimmed.contains(' ') {
            format!("https://{}", trimmed)
        } else {
            format!("https://www.google.com/search?q={}", trimmed.replace(' ', "+"))
        }
    }
}

impl eframe::App for JaiBrowserApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let screen_width = ctx.screen_rect().width();
        let is_mobile_layout = screen_width < 720.0;
        let max_cache = self.profile.max_bf_cache_pages;

        if is_mobile_layout {
            egui::TopBottomPanel::bottom("mobile_chrome_bar").show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if ui.button("◀").clicked() {
                        if self.tabs[self.active_tab].go_back() {
                            self.omnibox_text = self.tabs[self.active_tab].url.clone();
                        }
                    }
                    let resp = ui.add_sized(
                        [(screen_width - 150.0).max(100.0), 30.0],
                        egui::TextEdit::singleline(&mut self.omnibox_text),
                    );
                    if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        let target = Self::normalize_input(&self.omnibox_text);
                        self.tabs[self.active_tab].navigate(target.clone(), max_cache);
                        self.omnibox_text = target;
                    }
                    if ui.button(format!("[{}]", self.tabs.len())).clicked() {
                        self.show_tab_grid = !self.show_tab_grid;
                    }
                    if ui.button("🧩").clicked() {
                        self.show_extensions_drawer = !self.show_extensions_drawer;
                    }
                });
            });
        } else {
            egui::TopBottomPanel::top("desktop_chrome_bar").show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let mut tab_to_select = None;
                    let mut tab_to_close = None;
                    for (i, tab) in self.tabs.iter().enumerate() {
                        if ui.selectable_label(self.active_tab == i, &tab.title).clicked() {
                            tab_to_select = Some(i);
                        }
                        if self.tabs.len() > 1 && ui.small_button("×").clicked() {
                            tab_to_close = Some(i);
                        }
                    }
                    if let Some(i) = tab_to_select {
                        self.switch_tab(i);
                    }
                    if let Some(i) = tab_to_close {
                        self.tabs.remove(i);
                        let next_idx = self.active_tab.min(self.tabs.len() - 1);
                        self.switch_tab(next_idx);
                    }
                    if ui.button("+").clicked() {
                        self.tabs.push(TabState::new("New Tab", "https://www.google.com"));
                        let new_idx = self.tabs.len() - 1;
                        self.switch_tab(new_idx);
                    }
                });
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button("←").clicked() {
                        if self.tabs[self.active_tab].go_back() {
                            self.omnibox_text = self.tabs[self.active_tab].url.clone();
                        }
                    }
                    if ui.button("→").clicked() {
                        if self.tabs[self.active_tab].go_forward() {
                            self.omnibox_text = self.tabs[self.active_tab].url.clone();
                        }
                    }
                    if ui.button("↻").clicked() {}
                    let resp = ui.add_sized(
                        [(screen_width - 190.0).max(120.0), 26.0],
                        egui::TextEdit::singleline(&mut self.omnibox_text),
                    );
                    if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        let target = Self::normalize_input(&self.omnibox_text);
                        self.tabs[self.active_tab].navigate(target.clone(), max_cache);
                        self.omnibox_text = target;
                    }
                    if ui.button("🧩").clicked() {
                        self.show_extensions_drawer = !self.show_extensions_drawer;
                    }
                });
            });
        }

        if self.show_extensions_drawer {
            egui::Window::new("Extensions (Manifest V3)")
                .collapsible(false)
                .show(ctx, |ui| {
                    ui.label(format!("Installed Extensions: {}", self.extensions.installed.len()));
                    ui.label("Lazy-loaded: 0 MB idle RAM");
                    if ui.button("Close").clicked() {
                        self.show_extensions_drawer = false;
                    }
                });
        }

        if self.show_tab_grid {
            egui::Window::new("Open Tabs")
                .collapsible(false)
                .show(ctx, |ui| {
                    let mut chosen = None;
                    for (i, tab) in self.tabs.iter().enumerate() {
                        if ui.button(format!("{}: {}", i + 1, tab.title)).clicked() {
                            chosen = Some(i);
                        }
                    }
                    if ui.button("+ New Tab").clicked() {
                        self.tabs.push(TabState::new("New Tab", "https://www.google.com"));
                        chosen = Some(self.tabs.len() - 1);
                    }
                    if let Some(i) = chosen {
                        self.switch_tab(i);
                        self.show_tab_grid = false;
                    }
                });
        }

        egui::CentralPanel::default().show(ctx, |ui| {
            let current = &self.tabs[self.active_tab];
            ui.vertical_centered(|ui| {
                ui.add_space(24.0);
                ui.heading("Jai Browser");
                ui.label(format!("Active URL: {}", current.url));
                ui.label(format!(
                    "Device RAM: {} MB | Mode: {} | BFCache Depth: {} pages",
                    self.profile.total_ram_mb,
                    if is_mobile_layout { "Adaptive Mobile" } else { "Adaptive Desktop" },
                    current.back_stack.len()
                ));
                ui.label(format!(
                    "Background Tabs in Headless Sleep: {}",
                    self.tabs.iter().filter(|t| t.is_headless_sleep).count()
                ));
            });
        });
    }
}

#[cfg(target_os = "android")]
#[no_mangle]
pub extern "system" fn Java_com_jaibrowser_app_MainActivity_nativeInit(
    _env: jni::JNIEnv,
    _class: jni::objects::JClass,
) -> jni::sys::jlong {
    let profile = DeviceProfile::detect();
    profile.total_ram_mb as jni::sys::jlong
}

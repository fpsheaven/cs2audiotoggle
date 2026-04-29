#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::error::Error;
use std::fs;
use std::io;
use std::path::PathBuf;
use std::process::Command;

use eframe::egui::{self, RichText};
use serde::Deserialize;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

const POWERSHELL_SCRIPT: &str = r#"
$devices = Get-PnpDevice -Class AudioEndpoint |
  Where-Object { $_.InstanceId -like 'SWD\MMDEVAPI\{0.0.0.00000000}*' } |
  ForEach-Object {
    [PSCustomObject]@{
      Name = $_.FriendlyName
      CS2_ID = ($_.InstanceId -replace '^SWD\\MMDEVAPI\\', '').ToLowerInvariant()
    }
  }

ConvertTo-Json -InputObject @($devices) -Depth 3
"#;
const DEFAULT_CFG_FILENAME: &str = "audio_toggle.cfg";
const FPSHEAVEN_ICON_PNG: &[u8] = include_bytes!("../assets/fpsheaven-icon.png");
const MAX_SELECTED_ENDPOINTS: usize = 2;
const APP_TITLE: &str = "CS2 Audio Toggle";
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x08000000;

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([980.0, 560.0])
            .with_min_inner_size([800.0, 500.0])
            .with_icon(fpsheaven_icon())
            .with_title(APP_TITLE),
        ..Default::default()
    };

    eframe::run_native(
        APP_TITLE,
        options,
        Box::new(|cc| {
            apply_light_theme(&cc.egui_ctx);
            Ok(Box::new(SoundEndpointsApp::new()))
        }),
    )
}

struct SoundEndpointsApp {
    endpoints: Vec<AudioEndpoint>,
    selected_output_ids: Vec<String>,
    error: Option<String>,
    bind_key: String,
    capturing_bind_key: bool,
    save_message: Option<String>,
}

impl SoundEndpointsApp {
    fn new() -> Self {
        let mut app = Self {
            endpoints: Vec::new(),
            selected_output_ids: Vec::new(),
            error: None,
            bind_key: "i".to_owned(),
            capturing_bind_key: false,
            save_message: None,
        };

        app.refresh();
        app
    }

    fn refresh(&mut self) {
        match load_audio_endpoints() {
            Ok(endpoints) => {
                self.endpoints = endpoints;
                self.sync_checked_endpoints();
                self.error = None;
            }
            Err(error) => {
                self.error = Some(error.to_string());
            }
        }
    }

    fn checked_endpoint_count(&self) -> usize {
        self.selected_output_ids.len()
    }

    fn checked_output_ids(&self) -> Vec<&str> {
        self.selected_output_ids
            .iter()
            .map(String::as_str)
            .collect()
    }

    fn sync_checked_endpoints(&mut self) {
        if self.selected_output_ids.is_empty() {
            for endpoint in &self.endpoints {
                if endpoint.checked
                    && !push_selected_output_id(&mut self.selected_output_ids, &endpoint.cs2_id)
                {
                    break;
                }
            }
        }

        let endpoint_ids: Vec<String> = self
            .endpoints
            .iter()
            .map(|endpoint| endpoint.cs2_id.clone())
            .collect();
        let mut selected_output_ids = Vec::new();

        for selected_output_id in self.selected_output_ids.drain(..) {
            if selected_output_ids.len() == MAX_SELECTED_ENDPOINTS {
                break;
            }

            if endpoint_ids
                .iter()
                .any(|endpoint_id| endpoint_id == &selected_output_id)
            {
                push_selected_output_id(&mut selected_output_ids, &selected_output_id);
            }
        }

        self.selected_output_ids = selected_output_ids;

        for endpoint in &mut self.endpoints {
            endpoint.checked = self
                .selected_output_ids
                .iter()
                .any(|selected_id| selected_id == &endpoint.cs2_id);
        }
    }

    fn clear_selected_outputs(&mut self) {
        self.selected_output_ids.clear();

        for endpoint in &mut self.endpoints {
            endpoint.checked = false;
        }

        self.save_message = None;
    }
}

impl eframe::App for SoundEndpointsApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        apply_light_theme(ui.ctx());

        let frame = egui::Frame::central_panel(ui.style())
            .fill(egui::Color32::WHITE)
            .inner_margin(egui::Margin::symmetric(20, 18));

        egui::CentralPanel::default()
            .frame(frame)
            .show_inside(ui, |ui| self.show_content(ui));
    }
}

impl SoundEndpointsApp {
    fn show_content(&mut self, ui: &mut egui::Ui) {
        self.capture_bind_key(ui.ctx());
        ui.spacing_mut().item_spacing = egui::vec2(10.0, 8.0);

        ui.horizontal(|ui| {
            ui.heading(APP_TITLE);

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Refresh").clicked() {
                    self.refresh();
                }
            });
        });

        ui.add_space(6.0);
        ui.separator();
        ui.add_space(6.0);

        ui.label(format!("{} endpoint(s)", self.endpoints.len()));

        if let Some(error) = &self.error {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(
                    egui::Color32::from_rgb(190, 40, 40),
                    format!("PowerShell error: {error}"),
                );
            });
        }

        ui.add_space(6.0);

        let config_height = if self.checked_endpoint_count() == MAX_SELECTED_ENDPOINTS {
            208.0
        } else {
            96.0
        };
        let table_max_height = (ui.available_height() - config_height - 14.0).clamp(130.0, 280.0);
        let mut selected_output_ids = self.selected_output_ids.clone();
        let mut selection_changed = false;

        egui::ScrollArea::both()
            .max_height(table_max_height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                egui::Grid::new("audio_endpoints_grid")
                    .num_columns(4)
                    .striped(true)
                    .spacing([20.0, 8.0])
                    .show(ui, |ui| {
                        ui.label(RichText::new("Use").strong());
                        ui.label(RichText::new("Role").strong());
                        ui.label(RichText::new("Name").strong());
                        ui.label(RichText::new("Output Ids").strong());
                        ui.end_row();

                        for endpoint in &mut self.endpoints {
                            let was_checked = selected_output_ids
                                .iter()
                                .any(|selected_id| selected_id == &endpoint.cs2_id);
                            endpoint.checked = was_checked;

                            let can_change =
                                was_checked || selected_output_ids.len() < MAX_SELECTED_ENDPOINTS;
                            let response = ui.add_enabled(
                                can_change,
                                egui::Checkbox::new(&mut endpoint.checked, ""),
                            );

                            if response.changed() {
                                selection_changed = true;

                                match (was_checked, endpoint.checked) {
                                    (false, true) => {
                                        if !push_selected_output_id(
                                            &mut selected_output_ids,
                                            &endpoint.cs2_id,
                                        ) {
                                            endpoint.checked = false;
                                        }
                                    }
                                    (true, false) => {
                                        remove_selected_output_id(
                                            &mut selected_output_ids,
                                            &endpoint.cs2_id,
                                        );
                                    }
                                    _ => {}
                                }
                            }

                            ui.label(RichText::new(selected_output_role(
                                &selected_output_ids,
                                &endpoint.cs2_id,
                            )));
                            ui.label(&endpoint.name);
                            ui.monospace(&endpoint.cs2_id);
                            ui.end_row();
                        }
                    });
            });

        if selection_changed {
            self.selected_output_ids = selected_output_ids;
            self.sync_checked_endpoints();
            self.save_message = None;
        }

        ui.add_space(12.0);
        self.show_cs2_toggle_config(ui);
    }

    fn show_cs2_toggle_config(&mut self, ui: &mut egui::Ui) {
        let checked_count = self.checked_endpoint_count();
        let checked_output_ids = self.checked_output_ids();
        let mut config = if checked_output_ids.len() == MAX_SELECTED_ENDPOINTS {
            build_cs2_toggle_config(&self.bind_key, checked_output_ids[0], checked_output_ids[1])
        } else {
            String::new()
        };
        let mut has_config = !config.is_empty();

        egui::Frame::new()
            .fill(egui::Color32::from_rgb(248, 249, 250))
            .stroke(egui::Stroke::new(1.0, egui::Color32::from_gray(210)))
            .inner_margin(egui::Margin::symmetric(12, 10))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("CS2 Toggle").strong());
                    ui.label(
                        RichText::new(
                            "Click the fake/silent device first. Click the real audio output second.",
                        )
                        .weak(),
                    );
                });

                ui.add_space(4.0);

                ui.horizontal_wrapped(|ui| {
                    ui.label("Bind");
                    self.show_bind_capture(ui);

                    ui.label(
                        RichText::new(format!("{checked_count}/{MAX_SELECTED_ENDPOINTS}")).weak(),
                    );

                    ui.add_space(12.0);

                    if ui
                        .add_enabled(checked_count > 0, egui::Button::new("Clear"))
                        .clicked()
                    {
                        self.clear_selected_outputs();
                        config.clear();
                        has_config = false;
                    }

                    if ui
                        .add_enabled(has_config, egui::Button::new("Save .cfg"))
                        .clicked()
                    {
                        self.save_message = match save_config_to_desktop(&config) {
                            Ok(path) => Some(format!(
                                "Saved {}. Move the cfg file to common\\Counter-Strike Global Offensive\\game\\csgo\\cfg",
                                path.display()
                            )),
                            Err(error) => Some(format!("Save failed: {error}")),
                        };
                    }

                    if ui
                        .add_enabled(has_config, egui::Button::new("Copy"))
                        .clicked()
                    {
                        ui.ctx().copy_text(config.clone());
                    }
                });

                if let Some(save_message) = &self.save_message {
                    ui.add_space(4.0);
                    ui.label(RichText::new(save_message).weak());
                }

                if has_config {
                    ui.add_space(8.0);
                    show_config_preview(ui, &config);
                } else {
                    ui.add_space(4.0);
                    ui.label(RichText::new("No config generated.").weak());
                }
            });
    }

    fn show_bind_capture(&mut self, ui: &mut egui::Ui) {
        let label = if self.capturing_bind_key {
            "Press key".to_owned()
        } else {
            self.bind_key.clone()
        };
        let fill = if self.capturing_bind_key {
            egui::Color32::from_rgb(229, 241, 255)
        } else {
            ui.visuals().widgets.inactive.bg_fill
        };

        let response = ui.add_sized(
            [92.0, 24.0],
            egui::Button::new(RichText::new(label).monospace()).fill(fill),
        );

        if response.clicked() {
            self.capturing_bind_key = true;
        }
    }

    fn capture_bind_key(&mut self, ctx: &egui::Context) {
        if !self.capturing_bind_key {
            return;
        }

        let captured_key = ctx.input(|input| {
            input.events.iter().find_map(|event| match event {
                egui::Event::Key {
                    key,
                    pressed: true,
                    repeat: false,
                    ..
                } => cs2_bind_name_for_key(*key).map(str::to_owned),
                _ => None,
            })
        });

        if let Some(captured_key) = captured_key {
            self.bind_key = captured_key;
            self.capturing_bind_key = false;
        }
    }
}

#[derive(Debug, Deserialize)]
struct PowerShellAudioEndpoint {
    #[serde(rename = "Name")]
    name: String,
    #[serde(rename = "CS2_ID")]
    cs2_id: String,
}

#[derive(Debug)]
struct AudioEndpoint {
    name: String,
    cs2_id: String,
    checked: bool,
}

impl From<PowerShellAudioEndpoint> for AudioEndpoint {
    fn from(endpoint: PowerShellAudioEndpoint) -> Self {
        Self {
            name: endpoint.name,
            cs2_id: endpoint.cs2_id.to_ascii_lowercase(),
            checked: false,
        }
    }
}

fn load_audio_endpoints() -> Result<Vec<AudioEndpoint>, Box<dyn Error>> {
    let mut command = Command::new("powershell.exe");

    #[cfg(windows)]
    command.creation_flags(CREATE_NO_WINDOW);

    let output = command
        .args([
            "-NoProfile",
            "-WindowStyle",
            "Hidden",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            POWERSHELL_SCRIPT,
        ])
        .output()?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "PowerShell exited with {}: {}",
            output.status,
            stderr.trim()
        )
        .into());
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let trimmed = stdout.trim();

    if trimmed.is_empty() {
        return Ok(Vec::new());
    }

    let endpoints: Vec<PowerShellAudioEndpoint> = serde_json::from_str(trimmed)?;

    Ok(endpoints.into_iter().map(AudioEndpoint::from).collect())
}

fn apply_light_theme(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Light);
    ctx.set_visuals_of(egui::Theme::Light, egui::Visuals::light());
    ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(egui::SystemTheme::Light));
}

fn show_config_preview(ui: &mut egui::Ui, config: &str) {
    let preview_width = config_preview_width(config, ui.available_width());

    egui::Frame::new()
        .fill(egui::Color32::WHITE)
        .stroke(egui::Stroke::new(1.0, egui::Color32::from_gray(210)))
        .inner_margin(egui::Margin::symmetric(8, 7))
        .show(ui, |ui| {
            egui::ScrollArea::both()
                .id_salt("cs2_config_preview")
                .max_height(96.0)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.set_min_width(preview_width);
                    ui.spacing_mut().item_spacing.y = 2.0;

                    for line in config.lines() {
                        ui.add(
                            egui::Label::new(RichText::new(line).monospace())
                                .wrap_mode(egui::TextWrapMode::Extend),
                        );
                    }
                });
        });
}

fn config_preview_width(config: &str, available_width: f32) -> f32 {
    let longest_line = config
        .lines()
        .map(|line| line.chars().count())
        .max()
        .unwrap_or_default();

    available_width.max(longest_line as f32 * 7.4 + 24.0)
}

fn push_selected_output_id(selected_output_ids: &mut Vec<String>, output_id: &str) -> bool {
    if selected_output_ids
        .iter()
        .any(|selected_id| selected_id == output_id)
    {
        return true;
    }

    if selected_output_ids.len() == MAX_SELECTED_ENDPOINTS {
        return false;
    }

    selected_output_ids.push(output_id.to_owned());
    true
}

fn remove_selected_output_id(selected_output_ids: &mut Vec<String>, output_id: &str) {
    selected_output_ids.retain(|selected_id| selected_id != output_id);
}

fn selected_output_role(selected_output_ids: &[String], output_id: &str) -> &'static str {
    match selected_output_ids
        .iter()
        .position(|selected_id| selected_id == output_id)
    {
        Some(0) => "1 Fake",
        Some(1) => "2 Real",
        _ => "",
    }
}

fn build_cs2_toggle_config(bind_key: &str, fake_output_id: &str, real_output_id: &str) -> String {
    let bind_key = bind_key.trim();
    let bind_key = if bind_key.is_empty() { "i" } else { bind_key };
    let bind_key = escape_cs2_quoted_value(bind_key);
    let fake_output_id = escape_cs2_command_value(fake_output_id);
    let real_output_id = escape_cs2_command_value(real_output_id);
    format!(
        "unbind \"{bind_key}\";\n\
         alias \"audio_fake\" \"sound_device_override {fake_output_id}; alias audio_swap audio_real\";\n\
         alias \"audio_real\" \"sound_device_override {real_output_id}; alias audio_swap audio_fake\";\n\
         alias \"audio_swap\" \"audio_fake\";\n\
         bind \"{bind_key}\" \"audio_swap\";"
    )
}

fn escape_cs2_quoted_value(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

fn escape_cs2_command_value(value: &str) -> String {
    value.replace('"', "")
}

fn cs2_bind_name_for_key(key: egui::Key) -> Option<&'static str> {
    Some(match key {
        egui::Key::ArrowDown => "downarrow",
        egui::Key::ArrowLeft => "leftarrow",
        egui::Key::ArrowRight => "rightarrow",
        egui::Key::ArrowUp => "uparrow",
        egui::Key::Escape => "escape",
        egui::Key::Tab => "tab",
        egui::Key::Backspace => "backspace",
        egui::Key::Enter => "enter",
        egui::Key::Space => "space",
        egui::Key::Insert => "ins",
        egui::Key::Delete => "del",
        egui::Key::Home => "home",
        egui::Key::End => "end",
        egui::Key::PageUp => "pgup",
        egui::Key::PageDown => "pgdn",
        egui::Key::Colon => ":",
        egui::Key::Comma => ",",
        egui::Key::Backslash => "\\",
        egui::Key::Slash => "/",
        egui::Key::Pipe => "|",
        egui::Key::Questionmark => "?",
        egui::Key::Exclamationmark => "!",
        egui::Key::OpenBracket => "[",
        egui::Key::CloseBracket => "]",
        egui::Key::OpenCurlyBracket => "{",
        egui::Key::CloseCurlyBracket => "}",
        egui::Key::Backtick => "`",
        egui::Key::Minus => "-",
        egui::Key::Period => ".",
        egui::Key::Plus => "+",
        egui::Key::Equals => "=",
        egui::Key::Semicolon => "semicolon",
        egui::Key::Quote => "'",
        egui::Key::Num0 => "0",
        egui::Key::Num1 => "1",
        egui::Key::Num2 => "2",
        egui::Key::Num3 => "3",
        egui::Key::Num4 => "4",
        egui::Key::Num5 => "5",
        egui::Key::Num6 => "6",
        egui::Key::Num7 => "7",
        egui::Key::Num8 => "8",
        egui::Key::Num9 => "9",
        egui::Key::A => "a",
        egui::Key::B => "b",
        egui::Key::C => "c",
        egui::Key::D => "d",
        egui::Key::E => "e",
        egui::Key::F => "f",
        egui::Key::G => "g",
        egui::Key::H => "h",
        egui::Key::I => "i",
        egui::Key::J => "j",
        egui::Key::K => "k",
        egui::Key::L => "l",
        egui::Key::M => "m",
        egui::Key::N => "n",
        egui::Key::O => "o",
        egui::Key::P => "p",
        egui::Key::Q => "q",
        egui::Key::R => "r",
        egui::Key::S => "s",
        egui::Key::T => "t",
        egui::Key::U => "u",
        egui::Key::V => "v",
        egui::Key::W => "w",
        egui::Key::X => "x",
        egui::Key::Y => "y",
        egui::Key::Z => "z",
        egui::Key::F1 => "f1",
        egui::Key::F2 => "f2",
        egui::Key::F3 => "f3",
        egui::Key::F4 => "f4",
        egui::Key::F5 => "f5",
        egui::Key::F6 => "f6",
        egui::Key::F7 => "f7",
        egui::Key::F8 => "f8",
        egui::Key::F9 => "f9",
        egui::Key::F10 => "f10",
        egui::Key::F11 => "f11",
        egui::Key::F12 => "f12",
        egui::Key::F13 => "f13",
        egui::Key::F14 => "f14",
        egui::Key::F15 => "f15",
        egui::Key::F16 => "f16",
        egui::Key::F17 => "f17",
        egui::Key::F18 => "f18",
        egui::Key::F19 => "f19",
        egui::Key::F20 => "f20",
        egui::Key::F21 => "f21",
        egui::Key::F22 => "f22",
        egui::Key::F23 => "f23",
        egui::Key::F24 => "f24",
        egui::Key::F25 => "f25",
        egui::Key::F26 => "f26",
        egui::Key::F27 => "f27",
        egui::Key::F28 => "f28",
        egui::Key::F29 => "f29",
        egui::Key::F30 => "f30",
        egui::Key::F31 => "f31",
        egui::Key::F32 => "f32",
        egui::Key::F33 => "f33",
        egui::Key::F34 => "f34",
        egui::Key::F35 => "f35",
        egui::Key::Copy | egui::Key::Cut | egui::Key::Paste | egui::Key::BrowserBack => {
            return None
        }
    })
}

fn save_config_to_desktop(config: &str) -> Result<PathBuf, Box<dyn Error>> {
    let desktop = desktop_dir()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "Desktop folder not found"))?;
    let path = desktop.join(DEFAULT_CFG_FILENAME);
    fs::write(&path, config)?;

    Ok(path)
}

fn desktop_dir() -> Option<PathBuf> {
    let desktop = PathBuf::from(std::env::var_os("USERPROFILE")?).join("Desktop");

    desktop.is_dir().then_some(desktop)
}

fn fpsheaven_icon() -> egui::IconData {
    let image = image::load_from_memory(FPSHEAVEN_ICON_PNG)
        .expect("bundled FPSHEAVEN icon must decode")
        .resize_exact(64, 64, image::imageops::FilterType::Lanczos3)
        .to_rgba8();

    egui::IconData {
        rgba: image.into_raw(),
        width: 64,
        height: 64,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        build_cs2_toggle_config, cs2_bind_name_for_key, push_selected_output_id,
        remove_selected_output_id, selected_output_role,
    };
    use eframe::egui::Key;

    #[test]
    fn builds_cs2_toggle_config_for_two_outputs() {
        let config = build_cs2_toggle_config(
            "i",
            "{0.0.0.00000000}.{52b30f62-b2c6-43bb-b7c7-4330376feb42}",
            "{0.0.0.00000000}.{42928a17-0eca-4245-b5e8-4052c5fd1aa5}",
        );

        assert_eq!(
            config,
            "unbind \"i\";\n\
             alias \"audio_fake\" \"sound_device_override {0.0.0.00000000}.{52b30f62-b2c6-43bb-b7c7-4330376feb42}; alias audio_swap audio_real\";\n\
             alias \"audio_real\" \"sound_device_override {0.0.0.00000000}.{42928a17-0eca-4245-b5e8-4052c5fd1aa5}; alias audio_swap audio_fake\";\n\
             alias \"audio_swap\" \"audio_fake\";\n\
             bind \"i\" \"audio_swap\";"
        );
    }

    #[test]
    fn maps_key_events_to_cs2_bind_names() {
        assert_eq!(cs2_bind_name_for_key(Key::I), Some("i"));
        assert_eq!(cs2_bind_name_for_key(Key::Space), Some("space"));
        assert_eq!(cs2_bind_name_for_key(Key::ArrowRight), Some("rightarrow"));
        assert_eq!(cs2_bind_name_for_key(Key::F12), Some("f12"));
    }

    #[test]
    fn selected_outputs_keep_click_order_and_stop_at_two() {
        let mut selected_output_ids = Vec::new();

        assert!(push_selected_output_id(&mut selected_output_ids, "fake"));
        assert!(push_selected_output_id(&mut selected_output_ids, "real"));
        assert!(!push_selected_output_id(&mut selected_output_ids, "third"));

        assert_eq!(selected_output_ids, vec!["fake", "real"]);
        assert_eq!(selected_output_role(&selected_output_ids, "fake"), "1 Fake");
        assert_eq!(selected_output_role(&selected_output_ids, "real"), "2 Real");
        assert_eq!(selected_output_role(&selected_output_ids, "third"), "");

        remove_selected_output_id(&mut selected_output_ids, "fake");
        assert_eq!(selected_output_ids, vec!["real"]);

        assert!(push_selected_output_id(&mut selected_output_ids, "third"));
        assert_eq!(selected_output_ids, vec!["real", "third"]);
    }

    #[test]
    fn bundled_fpsheaven_icon_decodes() {
        let icon = super::fpsheaven_icon();

        assert_eq!(icon.width, 64);
        assert_eq!(icon.height, 64);
        assert_eq!(icon.rgba.len(), 64 * 64 * 4);
    }
}

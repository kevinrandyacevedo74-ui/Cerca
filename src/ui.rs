use crate::service::{self, Selection, Shared, Stage, State};
use cerca_core as net;
use eframe::egui::*;
use std::{net::Ipv4Addr, path::PathBuf, time::Duration};

const BG: Color32 = Color32::from_rgb(241, 246, 248);
const INK: Color32 = Color32::from_rgb(14, 40, 55);
const MUTED: Color32 = Color32::from_rgb(75, 99, 115);
const TEAL: Color32 = Color32::from_rgb(0, 106, 99);
const MINT: Color32 = Color32::from_rgb(164, 247, 215);
const SOFT: Color32 = Color32::from_rgb(221, 244, 238);
const WHITE: Color32 = Color32::WHITE;
const RED: Color32 = Color32::from_rgb(174, 54, 50);

pub struct Cerca {
    state: Shared,
    id: u16,
    address: String,
    pin: String,
    entry: Option<Entry>,
    #[cfg(target_os = "android")]
    activity: Option<android_activity::AndroidApp>,
    #[cfg(target_os = "android")]
    awake: bool,
}

#[derive(Clone, Copy)]
enum Entry {
    Address,
    Pin,
}

fn text(label: impl Into<String>, size: f32, color: Color32) -> RichText {
    RichText::new(label).size(size).color(color)
}

fn action(ui: &mut Ui, label: impl Into<String>, primary: bool) -> bool {
    let (fg, bg) = if primary { (WHITE, TEAL) } else { (TEAL, SOFT) };
    ui.add_sized(
        [ui.available_width(), 46.],
        Button::new(text(label, 16., fg).strong())
            .fill(bg)
            .stroke(Stroke::NONE)
            .corner_radius(12),
    )
    .clicked()
}

fn card(fill: Color32) -> Frame {
    Frame::new().fill(fill).inner_margin(20).corner_radius(21)
}

fn size(n: u64) -> String {
    let mut f = n as f64;
    for unit in ["B", "KB", "MB", "GB", "TB"] {
        if f < 1024. || unit == "TB" {
            return if unit == "B" {
                format!("{n} B")
            } else {
                format!("{f:.1} {unit}")
            };
        }
        f /= 1024.;
    }
    unreachable!()
}

fn device(mobile: bool, id: u16) -> String {
    format!("{} {:04}", if mobile { "Móvil" } else { "PC" }, id)
}

#[cfg(not(target_os = "android"))]
pub fn icon() -> IconData {
    let mut rgba = Vec::new();
    for y in 0..64i32 {
        for x in 0..64i32 {
            let (a, b) = if y < 32 { (x, y) } else { (63 - x, 63 - y) };
            let arrow = ((12..47).contains(&a) && (19..25).contains(&b))
                || ((37..54).contains(&a) && (a - 41 + (b - 21).abs()).abs() <= 4);
            let c = if arrow {
                MINT
            } else if (x - 32).pow(2) + (y - 32).pow(2) < 1024 {
                TEAL
            } else {
                Color32::TRANSPARENT
            };
            rgba.extend(c.to_array());
        }
    }
    IconData {
        rgba,
        width: 64,
        height: 64,
    }
}

fn logo(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(42., 42.), Sense::hover());
    let c = rect.center();
    ui.painter().circle_filled(c, 21., TEAL);
    for s in [-1., 1.] {
        let p = |x, y| c + vec2(x, y) * s;
        ui.painter()
            .line_segment([p(-10., -4.), p(10., -4.)], Stroke::new(3_f32, MINT));
        ui.painter().add(Shape::line(
            vec![p(5., -9.), p(10., -4.), p(5., 1.)],
            Stroke::new(3_f32, MINT),
        ));
    }
}

impl Cerca {
    pub fn new(cc: &eframe::CreationContext<'_>, dir: PathBuf) -> Self {
        let id = net::fresh_pin()[..4].parse().unwrap();
        Self::create(&cc.egui_ctx, service::start(dir, id), id)
    }

    fn create(ctx: &Context, state: Shared, id: u16) -> Self {
        let mut style = Style {
            visuals: Visuals::light(),
            ..Default::default()
        };
        style.spacing.item_spacing = vec2(9., 10.);
        style.spacing.interact_size.y = 34.;
        style.visuals.override_text_color = Some(INK);
        style.visuals.selection.bg_fill = SOFT;
        ctx.set_style(style);
        Self {
            state,
            id,
            address: String::new(),
            pin: String::new(),
            entry: None,
            #[cfg(target_os = "android")]
            activity: None,
            #[cfg(target_os = "android")]
            awake: false,
        }
    }

    #[cfg(target_os = "android")]
    pub fn with_activity(mut self, activity: Option<android_activity::AndroidApp>) -> Self {
        self.activity = activity;
        self
    }

    #[cfg(target_os = "android")]
    fn keep_awake(&mut self, active: bool) {
        use android_activity::WindowManagerFlags as Flags;
        if self.awake == active {
            return;
        }
        if let Some(app) = &self.activity {
            if active {
                app.set_window_flags(Flags::KEEP_SCREEN_ON, Flags::empty());
            } else {
                app.set_window_flags(Flags::empty(), Flags::KEEP_SCREEN_ON);
            }
            self.awake = active;
        }
    }

    fn identity(&self, ui: &mut Ui, state: &State) {
        card(INK).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(text("PARA RECIBIR", 12., MINT).strong());
            ui.label(text(device(cfg!(target_os = "android"), self.id), 23., WHITE).strong());
            let ips = state
                .ips
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("  ·  ");
            ui.label(text(
                if ips.is_empty() {
                    "Conecta el equipo a la Wi-Fi"
                } else {
                    &ips
                },
                15.,
                Color32::from_gray(205),
            ));
            ui.add_space(4.);
            if state.listening {
                let digits = format!("{} {}", &state.pin[..3], &state.pin[3..]);
                ui.label(text(digits, 38., MINT).monospace().strong());
                ui.label(text("Escribe este PIN en el equipo que envía.", 15., WHITE));
            } else {
                ui.label(text(
                    "No se pudo activar la recepción. Comprueba que no haya otra ventana abierta.",
                    15.,
                    WHITE,
                ));
            }
        });
        if let Some(msg) = &state.warning {
            ui.label(text(msg, 14., RED));
        }
    }

    fn home(&mut self, ui: &mut Ui, state: &mut State) -> bool {
        let mut pick = false;
        card(WHITE).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(text("Enviar un archivo", 22., INK).strong());
            if let Some(file) = &state.selection {
                ui.label(text(&file.info.name, 16., INK).strong());
                ui.label(text(size(file.info.size), 14., MUTED));
            } else {
                ui.label(text(
                    if cfg!(target_os = "android") {
                        "Fotos, vídeos y documentos de tu dispositivo."
                    } else {
                        "Arrastra un archivo aquí o elígelo en tu equipo."
                    },
                    15.,
                    MUTED,
                ));
            }
            let chosen = state.selection.is_some();
            if action(
                ui,
                if chosen {
                    "Cambiar archivo"
                } else {
                    "+   Elegir archivo"
                },
                !chosen,
            ) {
                state.warning = None;
                state.stage = Stage::Waiting("Preparando archivo…".into());
                pick = true;
            }
            ui.add_space(4.);
            ui.separator();
            ui.label(text("Equipos cercanos", 17., INK).strong());
            if state.peers.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    ui.add(Spinner::new().size(16.).color(TEAL));
                    ui.label(text("Buscando en tu red…", 14., MUTED));
                });
            }
            for peer in &state.peers {
                let label = format!("{}   ·   {}", device(peer.mobile, peer.id), peer.ip);
                if action(ui, label, chosen) {
                    self.address = peer.ip.to_string();
                    self.pin.clear();
                    if chosen {
                        self.entry = Some(Entry::Pin);
                    } else {
                        state.warning = Some("Primero elige el archivo que quieres enviar.".into());
                    }
                }
            }
            if action(ui, "Conectar por IP", false) {
                if chosen {
                    self.address.clear();
                    self.entry = Some(Entry::Address);
                    self.pin.clear();
                } else {
                    state.warning = Some("Primero elige el archivo que quieres enviar.".into());
                }
            }
        });
        pick
    }

    fn keypad(&mut self, ui: &mut Ui, mode: Entry, state: &mut State) {
        let ip_mode = matches!(mode, Entry::Address);
        let hint = if ip_mode {
            "Escribe la IP privada que ves en el otro equipo.".to_string()
        } else {
            format!("Usa el PIN que aparece en {}.", self.address)
        };
        let value = if ip_mode {
            &mut self.address
        } else {
            &mut self.pin
        };
        ui.label(
            text(
                if ip_mode {
                    "Dirección IP"
                } else {
                    "PIN del receptor"
                },
                23.,
                INK,
            )
            .strong(),
        );
        ui.label(text(hint, 15., MUTED));
        let mut key = String::new();
        let mut enter = false;
        ui.input(|i| {
            for event in &i.events {
                match event {
                    Event::Text(s) | Event::Paste(s) => key.push_str(s),
                    Event::Key {
                        key: Key::Backspace,
                        pressed: true,
                        ..
                    } => key.push('←'),
                    Event::Key {
                        key: Key::Enter,
                        pressed: true,
                        ..
                    } => enter = true,
                    _ => {}
                }
            }
        });
        ui.vertical_centered(|ui| {
            let shown = if value.is_empty() {
                if ip_mode {
                    "192.168.…"
                } else {
                    "• • • • • •"
                }
            } else {
                value.as_str()
            };
            ui.label(text(shown, 24., if value.is_empty() { MUTED } else { TEAL }).monospace());
        });
        for row in [
            ["1", "2", "3"],
            ["4", "5", "6"],
            ["7", "8", "9"],
            [if ip_mode { "." } else { "C" }, "0", "←"],
        ] {
            ui.columns(3, |cols| {
                for (col, label) in cols.iter_mut().zip(row) {
                    if action(col, label, false) {
                        key.push_str(label);
                    }
                }
            });
        }
        for ch in key.chars() {
            match ch {
                '←' => {
                    value.pop();
                }
                'C' => value.clear(),
                _ if value.len() < if ip_mode { 15 } else { 6 }
                    && (ch.is_ascii_digit() || (ip_mode && ch == '.')) =>
                {
                    value.push(ch)
                }
                _ => {}
            }
        }
        let ip = self
            .address
            .parse::<Ipv4Addr>()
            .ok()
            .filter(|v| net::local(*v) && !state.ips.contains(v));
        let valid = ip.is_some() && (ip_mode || self.pin.len() == 6);
        let go = ui
            .add_enabled_ui(valid, |ui| {
                action(
                    ui,
                    if ip_mode {
                        "Continuar"
                    } else {
                        "Solicitar envío"
                    },
                    true,
                )
            })
            .inner;
        if valid && (go || enter) {
            if ip_mode {
                self.entry = Some(Entry::Pin);
            } else if let Some(file) = state.selection.clone() {
                state.stage = Stage::Waiting("Conectando…".into());
                self.entry = None;
                service::send(
                    self.state.clone(),
                    ip.unwrap(),
                    std::mem::take(&mut self.pin),
                    file,
                );
            }
        }
        if action(ui, "Volver", false) || ui.input(|i| i.key_pressed(Key::Escape)) {
            self.entry = None;
            self.pin.clear();
        }
    }
}

fn transfer(ui: &mut Ui, state: &mut State) {
    match &state.stage {
        Stage::Request(addr, offer, reply) => {
            ui.label(text("Solicitud de archivo", 23., INK).strong());
            ui.label(text(format!("Desde {addr}"), 15., MUTED));
            ui.label(text(&offer.name, 18., INK).strong());
            ui.label(text(size(offer.size), 16., TEAL));
            ui.label(text(
                "Acepta solo si reconoces el envío. Caduca en 90 segundos.",
                15.,
                MUTED,
            ));
            let accept = action(ui, "Aceptar y guardar", true);
            if accept || action(ui, "Rechazar", false) {
                let _ = reply.send(accept);
                state.stage = if accept {
                    Stage::Transfer(false, offer.clone(), 0)
                } else {
                    Stage::Waiting("Rechazando…".into())
                };
            }
        }
        Stage::Waiting(msg) => {
            ui.spinner();
            ui.label(text(msg, 19., INK).strong());
            if state.can_cancel() && action(ui, "Cancelar", false) {
                state.cancel();
            }
        }
        Stage::Transfer(send, offer, n) => {
            let ratio = *n as f32 / offer.size.max(1) as f32;
            let title = if *n == offer.size {
                "Verificando y guardando…"
            } else if *send {
                "Enviando…"
            } else {
                "Recibiendo…"
            };
            ui.label(text(title, 22., INK).strong());
            ui.label(text(&offer.name, 16., INK));
            ui.add(ProgressBar::new(ratio).fill(TEAL).show_percentage());
            ui.label(text(
                format!("{} de {}", size(*n), size(offer.size)),
                14.,
                MUTED,
            ));
            if *n < offer.size && action(ui, "Cancelar", false) {
                state.cancel();
            }
        }
        Stage::Success(msg) | Stage::Error(msg) => {
            let success = matches!(state.stage, Stage::Success(_));
            let (title, color) = if success {
                ("Transferencia completa", TEAL)
            } else {
                ("Transferencia detenida", RED)
            };
            ui.label(text(title, 22., color).strong());
            ui.label(text(msg, 16., INK));
            if action(ui, "Listo", true) {
                state.stage = Stage::Idle;
                state.warning = None;
            }
        }
        Stage::Idle => {}
    }
}

impl eframe::App for Cerca {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        let shared = self.state.clone();
        let mut state = shared.lock().unwrap();
        #[cfg(target_os = "android")]
        self.keep_awake(matches!(
            state.stage,
            Stage::Transfer(..) | Stage::Request(..) | Stage::Waiting(..)
        ));
        let idle = matches!(state.stage, Stage::Idle);
        if idle {
            if let Some(path) = ctx.input(|i| i.raw.dropped_files.first()?.path.clone()) {
                match Selection::from_path(path, None) {
                    Ok(file) => state.selection = Some(file),
                    Err(e) => state.warning = Some(e.to_string()),
                }
            }
        } else {
            self.entry = None;
        }
        let mut pick = false;
        ctx.request_repaint_after(Duration::from_millis(if idle { 350 } else { 100 }));
        CentralPanel::default().frame(Frame::new().fill(BG).inner_margin(16)).show(ctx,|ui| {
            ScrollArea::vertical().auto_shrink([false,false]).show(ui,|ui| {
                ui.vertical_centered(|ui| {
                    ui.set_max_width(ui.available_width().min(810.));
                    ui.horizontal(|ui| {
                        logo(ui);
                        ui.label(text("Cerca",27.,INK).strong());
                        ui.with_layout(Layout::right_to_left(Align::Center),|ui| {
                            ui.label(text("Red local",14.,TEAL).strong());
                        });
                    });
                    ui.add_space(10.);
                    ui.with_layout(Layout::top_down(Align::Min),|ui| {
                        if idle && self.entry.is_none() {
                            if ui.available_width() >= 650. {
                                ui.columns(2,|cols| {
                                    self.identity(&mut cols[0],&state);
                                    pick=self.home(&mut cols[1],&mut state);
                                });
                            } else {
                                self.identity(ui,&state);
                                pick=self.home(ui,&mut state);
                            }
                            ui.add_space(4.);
                            ui.label(text("Abre Cerca en ambos equipos y mantenlos en la misma Wi-Fi.",14.,MUTED));
                        } else {
                            ui.vertical_centered(|ui| {
                                ui.set_max_width(ui.available_width().min(420.));
                                card(WHITE).show(ui,|ui| {
                                    ui.set_min_width(ui.available_width());
                                    ui.with_layout(Layout::top_down(Align::Min),|ui| {
                                        if let Some(mode) = self.entry {self.keypad(ui,mode,&mut state);}
                                        else {transfer(ui,&mut state);}
                                    });
                                });
                            });
                        }
                    });
                });
            });
        });
        drop(state);
        if pick {
            service::pick(shared);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::App;

    #[test]
    fn phone_tablet_and_desktop_controls_fit() {
        for width in [320., 360., 768., 840., 1280.] {
            let ctx = Context::default();
            let mut frame = eframe::Frame::_new_kittest();
            let mut app = Cerca::create(&ctx, service::initial(), 3210);
            {
                let mut state = app.state.lock().unwrap();
                state.listening = true;
                state.ips = vec!["192.168.100.100".parse().unwrap()];
            }
            for entry in [None, Some(Entry::Address), Some(Entry::Pin)] {
                app.entry = entry;
                app.address = "192.168.100.111".into();
                let input = RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 950.))),
                    ..Default::default()
                };
                let output = ctx.run(input, |ctx| app.update(ctx, &mut frame));
                let mut labels = Vec::new();
                for shape in output.shapes {
                    if let Shape::Text(t) = shape.shape {
                        let bounds = t.visual_bounding_rect();
                        assert!(
                            bounds.min.x >= -1. && bounds.max.x <= width + 1.,
                            "{width} {:?} {:?}",
                            t.galley.text(),
                            bounds
                        );
                        labels.push(t.galley.text().to_owned());
                    }
                }
                let expected = match entry {
                    None => "Elegir archivo",
                    Some(Entry::Address) => "Continuar",
                    Some(Entry::Pin) => "Solicitar envío",
                };
                assert!(
                    labels.iter().any(|s| s.contains(expected)),
                    "missing {expected} in {labels:?}"
                );
            }
        }
    }
}

use crate::service::Job;
use crate::service::{self, Selection, Shared, Stage, State};
use cerca_core::cloud::{Device, Parcel};
use eframe::egui::*;
use std::{path::PathBuf, time::Duration};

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
    user: String,
    password: String,
    label: String,
    create: bool,
    reveal: bool,
    panel: Panel,
    #[cfg(target_os = "android")]
    input: usize,
    #[cfg(target_os = "android")]
    shift: bool,
    #[cfg(target_os = "android")]
    symbols: bool,
    #[cfg(target_os = "android")]
    activity: Option<android_activity::AndroidApp>,
    #[cfg(target_os = "android")]
    awake: bool,
}

#[derive(Clone)]
enum Panel {
    Home,
    Account,
    Target(Device),
    Unlink(Device),
    Discard(Parcel),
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
        Self::create(&cc.egui_ctx, service::start(dir))
    }

    fn create(ctx: &Context, state: Shared) -> Self {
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
            user: String::new(),
            password: String::new(),
            label: if cfg!(target_os = "android") {
                "Mi Huawei"
            } else {
                "Mi PC"
            }
            .into(),
            create: false,
            reveal: false,
            panel: Panel::Home,
            #[cfg(target_os = "android")]
            input: 0,
            #[cfg(target_os = "android")]
            shift: false,
            #[cfg(target_os = "android")]
            symbols: false,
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

    fn auth(&mut self, ui: &mut Ui) -> Option<Job> {
        ui.label(
            text(
                if self.create {
                    "Crea tu cuenta"
                } else {
                    "Inicia sesión"
                },
                25.,
                INK,
            )
            .strong(),
        );
        ui.label(text(
            "Usa la misma cuenta en tu PC, teléfono y tableta para vincularlos.",
            15.,
            MUTED,
        ));
        for (i, (label, value)) in [
            ("Usuario", &mut self.user),
            ("Contraseña", &mut self.password),
            ("Nombre de este equipo", &mut self.label),
        ]
        .into_iter()
        .enumerate()
        {
            ui.label(text(label, 14., INK).strong());
            let hide = i == 1 && !self.reveal;
            #[cfg(not(target_os = "android"))]
            ui.add_sized(
                [ui.available_width(), 40.],
                TextEdit::singleline(value)
                    .password(hide)
                    .char_limit(128)
                    .font(FontId::proportional(17.)),
            );
            #[cfg(target_os = "android")]
            {
                let shown = if value.is_empty() {
                    "Toca para escribir".into()
                } else if hide {
                    "•".repeat(value.chars().count().min(18))
                } else {
                    value
                        .chars()
                        .rev()
                        .take(23)
                        .collect::<String>()
                        .chars()
                        .rev()
                        .collect()
                };
                if ui
                    .add_sized(
                        [ui.available_width(), 40.],
                        Button::new(text(shown, 16., INK)).fill(if self.input == i {
                            SOFT
                        } else {
                            BG
                        }),
                    )
                    .clicked()
                {
                    self.input = i;
                }
            }
            if i == 1 {
                ui.checkbox(&mut self.reveal, "Mostrar contraseña");
            }
        }
        if self.create {
            ui.label(text("Usa al menos 10 caracteres. Guarda tu contraseña en un lugar seguro. No se puede recuperar.",14.,MUTED));
        }
        #[cfg(target_os = "android")]
        self.keyboard(ui);
        if action(
            ui,
            if self.create {
                "Crear cuenta"
            } else {
                "Iniciar sesión"
            },
            true,
        ) || ui.input(|i| i.key_pressed(Key::Enter))
        {
            self.reveal = false;
            return Some(Job::Auth {
                create: self.create,
                user: self.user.clone(),
                password: std::mem::take(&mut self.password),
                label: self.label.clone(),
            });
        }
        if action(
            ui,
            if self.create {
                "Ya tengo cuenta"
            } else {
                "Crear cuenta"
            },
            false,
        ) {
            self.create = !self.create;
        }
        None
    }

    // NativeActivity text IMEs differ between Huawei firmware versions.
    // Offer a complete in-app keyboard that works without a keyboard service.
    #[cfg(target_os = "android")]
    fn keyboard(&mut self, ui: &mut Ui) {
        let mut press = None;
        let fields = ["Usuario", "Contraseña", "Equipo"];
        let value = match self.input {
            0 => &mut self.user,
            1 => &mut self.password,
            _ => &mut self.label,
        };
        let shown = if self.input == 1 && !self.reveal {
            "•".repeat(value.chars().count().min(16))
        } else {
            value
                .chars()
                .rev()
                .take(18)
                .collect::<String>()
                .chars()
                .rev()
                .collect()
        };
        ui.label(text(
            format!("{}  ·  {}│", fields[self.input], shown),
            14.,
            TEAL,
        ));
        let rows = if self.symbols {
            ["1234567890", "@#$%&*+-=?", "!.,:;_()[]", "/\\^~{}<>|"]
        } else {
            ["1234567890", "qwertyuiop", "asdfghjklñ", "zxcvbnm.-_"]
        };
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing = vec2(3., 4.);
            ui.spacing_mut().button_padding = vec2(1., 3.);
            for row in rows {
                ui.columns(row.chars().count(), |cols| {
                    for (col, ch) in cols.iter_mut().zip(row.chars()) {
                        let key = if self.shift {
                            ch.to_uppercase().to_string()
                        } else {
                            ch.to_string()
                        };
                        if col
                            .add_sized(
                                [col.available_width(), 39.],
                                Button::new(text(&key, 16., INK)).fill(BG),
                            )
                            .clicked()
                        {
                            press = Some(key);
                        }
                    }
                });
            }
            ui.columns(4, |c| {
                if action(&mut c[0], "May.", self.shift) {
                    self.shift = !self.shift;
                }
                if action(&mut c[1], if self.symbols { "abc" } else { "@#" }, false) {
                    self.symbols = !self.symbols;
                }
                if action(&mut c[2], "Esp.", false) {
                    press = Some(" ".into());
                }
                if action(&mut c[3], "←", false) {
                    value.pop();
                }
            });
        });
        if let Some(ch) = press {
            if value.chars().count() < 128 {
                value.push_str(&ch);
            }
            self.shift = false;
        }
        ui.columns(2, |c| {
            if c[0].button("Borrar campo").clicked() {
                value.clear();
            }
            if c[1].button("Siguiente →").clicked() {
                self.input = (self.input + 1) % 3;
            }
        });
    }

    fn home(&mut self, ui: &mut Ui, state: &mut State, pick: &mut bool) -> Option<Job> {
        let acc = state.account.as_ref()?;
        let mut job = None;
        card(INK).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(text(format!("@{}   ·   {}", acc.user, acc.label), 19., MINT).strong());
            if ui
                .add(
                    Button::new(text("Mis dispositivos", 14., WHITE))
                        .fill(TEAL)
                        .corner_radius(9),
                )
                .clicked()
            {
                self.panel = Panel::Account;
            }
        });
        if let Some(warning) = &state.warning {
            ui.label(text(warning, 14., RED));
        }
        let mut send = |ui: &mut Ui, panel: &mut Panel| {
            card(WHITE).show(ui,|ui|{
        ui.set_min_width(ui.available_width());
        ui.label(text("Enviar",22.,INK).strong());
        if let Some(file)=&state.selection{
            ui.label(text(&file.info.name,16.,INK).strong());
            ui.label(text(size(file.info.size),14.,MUTED));
        }else{ui.label(text("Elige un archivo y el equipo que lo recibirá.",15.,MUTED));}
        let chosen=state.selection.is_some();
        if action(ui,if chosen{"Cambiar archivo"}else{"+   Elegir archivo"},!chosen){*pick=true;}
        if state.mailbox.devices.is_empty(){
           ui.label(text("Para añadir otro equipo, abre Cerca allí e inicia sesión con esta misma cuenta.",15.,MUTED));
        }
        for d in &state.mailbox.devices{
           let status=if state.nearby(&d.id).is_some(){"Red local"}else if d.online{"En línea"}else{"Buzón"};
           if action(ui,format!("{}  ·  {status}",d.label),chosen){
             if chosen{*panel=Panel::Target(d.clone());}else{*pick=true;}
           }
        }
      });
        };
        let mut inbox = |ui: &mut Ui, panel: &mut Panel| {
            card(WHITE).show(ui,|ui|{
        ui.set_min_width(ui.available_width());
        ui.label(text("Recibidos",22.,INK).strong());
        if state.mailbox.pending.is_empty(){
           ui.label(text("Tu buzón está vacío.",16.,TEAL).strong());
           ui.label(text("Los archivos enviados por Internet estarán disponibles aquí durante 24 horas.",15.,MUTED));
        }
        for p in &state.mailbox.pending{
          ui.separator();
          let sender=state.mailbox.devices.iter().find(|d|d.id==p.sender).map(|d|d.label.as_str()).unwrap_or("Equipo");
          ui.label(text(&p.info.name,16.,INK).strong());
          ui.label(text(format!("{sender}  ·  {}",size(p.info.size)),14.,MUTED));
          if action(ui,"Descargar",true){job=Some(Job::Fetch(p.clone()));}
          if ui.link("Descartar").clicked(){*panel=Panel::Discard(p.clone());}
        }
      });
        };
        if ui.available_width() >= 650. {
            ui.columns(2, |c| {
                send(&mut c[0], &mut self.panel);
                inbox(&mut c[1], &mut self.panel);
            });
        } else {
            send(ui, &mut self.panel);
            inbox(ui, &mut self.panel);
        }
        if ui.link("Actualizar dispositivos y buzón").clicked() {
            state.refresh = true;
        }
        job
    }

    fn panel(&mut self, ui: &mut Ui, state: &State) -> Option<Job> {
        let s = state.account.as_ref()?;
        match self.panel.clone() {
            Panel::Account => {
                ui.label(text("Mis dispositivos", 23., INK).strong());
                ui.label(text(format!("{}  ·  Este equipo", s.label), 16., TEAL));
                ui.label(text("Inicia sesión con la misma cuenta en cada equipo. Usa nombres diferentes para distinguirlos.",15.,MUTED));
                for d in &state.mailbox.devices {
                    ui.separator();
                    ui.label(text(&d.label, 17., INK).strong());
                    if ui.link("Desvincular").clicked() {
                        self.panel = Panel::Unlink(d.clone());
                    }
                }
                ui.separator();
                if action(ui, "Cerrar sesión aquí", false) {
                    self.panel = Panel::Unlink(Device {
                        id: s.id.clone(),
                        label: s.label.clone(),
                        online: true,
                    });
                }
            }
            Panel::Target(d) => {
                let file = state.selection.clone()?;
                ui.label(text(format!("Enviar a {}", d.label), 21., INK).strong());
                ui.label(text(
                    format!("{}  ·  {}", file.info.name, size(file.info.size)),
                    16.,
                    MUTED,
                ));
                if let Some(ip) = state.nearby(&d.id) {
                    if action(ui, "Enviar por red local", true) {
                        return Some(Job::Send(d, file, Some(ip)));
                    }
                }
                ui.label(text("Por Internet se guarda una copia cifrada durante 24 horas. El destinatario puede estar desconectado.",15.,MUTED));
                if file.info.size <= 100 * 1024 * 1024 {
                    if action(ui, "Enviar por Internet", true) {
                        return Some(Job::Send(d, file, None));
                    }
                } else {
                    ui.label(text("Para más de 100 MB usa la red local.", 15., RED));
                }
            }
            Panel::Unlink(d) => {
                ui.label(text(format!("¿Desvincular {}?", d.label), 22., INK).strong());
                ui.label(text("Se cerrará su sesión y se borrarán sus envíos y descargas pendientes. Para vincularlo otra vez, inicia sesión.",15.,MUTED));
                if action(ui, "Confirmar y desvincular", true) {
                    return Some(Job::Revoke(d.id));
                }
            }
            Panel::Discard(p) => {
                ui.label(text("¿Descartar el archivo?", 20., INK).strong());
                ui.label(text(&p.info.name, 16., MUTED));
                if action(ui, "Eliminar del buzón", true) {
                    return Some(Job::Discard(p.id));
                }
            }
            Panel::Home => {}
        }
        if action(ui, "Volver", false) {
            self.panel = Panel::Home;
        }
        None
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
                ("Listo", TEAL)
            } else {
                ("No se pudo completar", RED)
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
        let idle = matches!(state.stage, Stage::Idle);
        #[cfg(target_os = "android")]
        self.keep_awake(matches!(
            state.stage,
            Stage::Waiting(..) | Stage::Request(..) | Stage::Transfer(..)
        ));
        if idle && state.account.is_some() {
            if let Some(path) = ctx.input(|i| i.raw.dropped_files.first()?.path.clone()) {
                match Selection::from_path(path, None) {
                    Ok(file) => state.selection = Some(file),
                    Err(e) => state.warning = Some(e.to_string()),
                }
                self.panel = Panel::Home;
            }
        } else {
            self.panel = Panel::Home;
        }
        let mut pick = false;
        let mut job = None;
        ctx.request_repaint_after(Duration::from_millis(if idle { 400 } else { 100 }));
        CentralPanel::default()
            .frame(Frame::new().fill(BG).inner_margin(14))
            .show(ctx, |ui| {
                let home = idle && state.account.is_some() && matches!(self.panel, Panel::Home);
                ScrollArea::vertical()
                    .id_salt((
                        idle,
                        home,
                        state.account.is_some(),
                        std::mem::discriminant(&self.panel),
                    ))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.vertical_centered(|ui| {
                            ui.set_max_width(ui.available_width().min(if home {
                                840.
                            } else {
                                430.
                            }));
                            ui.horizontal(|ui| {
                                logo(ui);
                                ui.label(text("Cerca", 26., INK).strong());
                                if state.account.is_some() {
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.label(
                                            text(
                                                if state.connected {
                                                    "En línea"
                                                } else {
                                                    "Sin sincronizar"
                                                },
                                                14.,
                                                TEAL,
                                            )
                                            .strong(),
                                        );
                                    });
                                }
                            });
                            ui.add_space(5.);
                            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                                if home {
                                    job = self.home(ui, &mut state, &mut pick);
                                } else {
                                    card(WHITE).show(ui, |ui| {
                                        ui.set_min_width(ui.available_width());
                                        if !idle {
                                            transfer(ui, &mut state);
                                        } else if state.account.is_none() {
                                            job = self.auth(ui);
                                        } else {
                                            job = self.panel(ui, &state);
                                        }
                                    });
                                }
                            });
                        });
                    });
            });
        if job.is_some() || pick {
            self.panel = Panel::Home;
            state.stage = Stage::Waiting(
                if pick {
                    "Preparando archivo…"
                } else {
                    "Conectando…"
                }
                .into(),
            );
        }
        drop(state);
        if let Some(task) = job {
            service::launch(shared, task);
        } else if pick {
            service::pick(shared);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::App;
    use serde_json::json;

    #[test]
    fn account_and_mailbox_fit_phone_tablet_and_desktop() {
        let temp = tempfile::tempdir().unwrap();
        let ctx = Context::default();
        let mut frame = eframe::Frame::_new_kittest();
        let shared = service::initial(temp.path().to_owned());
        shared.lock().unwrap().account = None;
        let mut app = Cerca::create(&ctx, shared.clone());
        for signed_in in [false, true] {
            if signed_in {
                let mut state = shared.lock().unwrap();
                state.account=Some(serde_json::from_value(json!({
                    "id":"1".repeat(32),"user":"prueba","label":"Mi PC","secret":vec![0;32],"token":"a".repeat(64)
                })).unwrap());
                state.mailbox.devices.push(Device {
                    id: "2".repeat(32),
                    label: "Mi Huawei".into(),
                    online: true,
                });
                state.mailbox.pending.push(Parcel {
                    id: "3".repeat(32),
                    sender: "2".repeat(32),
                    info: cerca_core::Offer {
                        name: "Prueba.jpg".into(),
                        size: 400,
                    },
                });
                let file = temp.path().join("session");
                crate::store::save(
                    &file,
                    state.account.as_ref().unwrap(),
                    &state.mailbox.devices,
                )
                .unwrap();
                let (restored, devices) = crate::store::load(&file).unwrap();
                assert_eq!(restored.user, "prueba");
                assert_eq!(devices.len(), 1);
                assert!(!devices[0].online);
            }
            for width in [320., 360., 768., 880., 1280.] {
                let input = RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 1100.))),
                    ..Default::default()
                };
                let output = ctx.run(input, |ctx| app.update(ctx, &mut frame));
                let mut labels = Vec::new();
                for shape in output.shapes {
                    if let Shape::Text(t) = shape.shape {
                        if t.galley.text().is_empty() {
                            continue;
                        }
                        let bounds = t.visual_bounding_rect();
                        assert!(
                            bounds.min.x >= -1. && bounds.max.x <= width + 1.,
                            "{width} {:?} {:?}",
                            t.galley.text(),
                            bounds
                        );
                        labels.push(t.galley.text().to_string());
                    }
                }
                let expected = if signed_in {
                    ["Elegir archivo", "Mi Huawei", "Descargar"]
                } else {
                    ["Crear cuenta", "Contraseña", "Iniciar sesión"]
                };
                for label in expected {
                    assert!(
                        labels.iter().any(|s| s.contains(label)),
                        "missing {label} in {labels:?}"
                    );
                }
                assert!(!labels.iter().any(|s| s.contains("PIN")));
            }
        }
    }
}

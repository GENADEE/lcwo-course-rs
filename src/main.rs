//! LCWO Course RS — Rust-копия страницы курса Коха с lcwo.net
//! (https://lcwo.net/courselesson, 40 уроков) с CW-движком, портированным
//! из jscwlib (https://fkurz.net/ham/jscwlib.html).
//!
//! Слои: cw.rs (jscwlib) -> audio.rs (cpal) -> course.rs (LCWO logic) -> UI.

mod audio;
mod course;
mod cw;
mod morse_tables;
mod store;

use audio::Player;
use course::{check, Diff, RealSpeed};
use eframe::egui;
use egui::{Color32, ComboBox, FontFamily, FontId, RichText, Sense, TextEdit, TextStyle, Ui, Vec2};
use store::{tr, Settings};

/// Fonts embedded for the LCWO look (body text is serif "Times", tables are
/// sans "Verdana", textarea is monospace — all cover Cyrillic; DejaVu fonts
/// are freely embeddable).
const DEJAVU_MONO: &[u8] = include_bytes!("../assets/DejaVuSansMono.ttf");
const DEJAVU_SERIF: &[u8] = include_bytes!("../assets/DejaVuSerif.ttf");
const DEJAVU_SANS: &[u8] = include_bytes!("../assets/DejaVuSans.ttf");

const LCWO_GREEN: Color32 = Color32::from_rgb(0x00, 0xaa, 0x00);
const LCWO_RED: Color32 = Color32::from_rgb(0xaa, 0x00, 0x00);
const LCWO_BLUE: Color32 = Color32::from_rgb(0x11, 0x11, 0xff);
const LCWO_TH: Color32 = Color32::from_rgb(0xaa, 0xaa, 0xff);
const LCWO_TEXT: Color32 = Color32::from_rgb(0x22, 0x22, 0x22);
const LCWO_WARN_BG: Color32 = Color32::from_rgb(0xce, 0xf0, 0x10);

/// Player slots, mirroring LCWO's pa[1], pa[2], pa[3].
const P_PREVIEW: usize = 0;
const P_PREVIEW2: usize = 1;
const P_PRACTICE: usize = 2;

struct CheckResult {
    sent: Vec<String>,
    received: Vec<String>,
    diffs: Vec<Vec<(char, Diff)>>,
    errs: Vec<usize>,
    total_errors: usize,
    groups: usize,
    characters: usize,
    errpct: f64,
    lserrors: usize,
    lserrpct: f64,
    real: RealSpeed,
    good: bool,
    accuracy: f64,
}
impl Clone for CheckResult {
    fn clone(&self) -> Self {
        CheckResult {
            sent: self.sent.clone(),
            received: self.received.clone(),
            diffs: self.diffs.clone(),
            errs: self.errs.clone(),
            total_errors: self.total_errors,
            groups: self.groups,
            characters: self.characters,
            errpct: self.errpct,
            lserrors: self.lserrors,
            lserrpct: self.lserrpct,
            real: self.real,
            good: self.good,
            accuracy: self.accuracy,
        }
    }
}

struct App {
    settings: Settings,
    players: Vec<Player>,
    _stream: Option<cpal::Stream>,
    audio_error: Option<String>,
    tab: usize,
    /// generated practice text (sent groups; hidden on LCWO)
    practice_text: String,
    /// textarea content (received)
    input: String,
    /// currently selected character (LCWO id="nc")
    nc: char,
    /// show the settings popup of the player widgets (jscwlib "gear")
    show_player_settings: bool,
    result: Option<CheckResult>,
    /// formatwarning shown when group counts mismatch (LCWO checkspaces())
    space_warning: bool,
    // Ctrl double-tap detection (courselesson.php keypressed())
    prev_ctrl: bool,
    last_ctrl_tap: f64,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let mut settings = Settings::load();
        settings.lesson = settings.lesson.clamp(1, 40);
        settings.duration = settings.duration.clamp(1, 5);
        settings.koch_randomlength = settings.koch_randomlength.clamp(0, 18);

        // fonts: serif body (LCWO/Times), sans widgets (LCWO/Verdana),
        // monospace textarea with Cyrillic support
        let mut fonts = egui::FontDefinitions::default();
        fonts.font_data.insert(
            "dejavu_serif".into(),
            egui::FontData::from_static(DEJAVU_SERIF).into(),
        );
        fonts.font_data.insert(
            "dejavu_sans".into(),
            egui::FontData::from_static(DEJAVU_SANS).into(),
        );
        fonts.font_data.insert(
            "dejavu_mono".into(),
            egui::FontData::from_static(DEJAVU_MONO).into(),
        );
        fonts
            .families
            .insert(FontFamily::Name("serif".into()), vec!["dejavu_serif".into()]);
        // proportional: sans primary (Verdana-ish), serif fallback
        fonts
            .families
            .get_mut(&FontFamily::Proportional)
            .unwrap()
            .insert(0, "dejavu_sans".into());
        fonts
            .families
            .get_mut(&FontFamily::Proportional)
            .unwrap()
            .push("dejavu_serif".into());
        fonts
            .families
            .get_mut(&FontFamily::Monospace)
            .unwrap()
            .insert(0, "dejavu_mono".into());
        cc.egui_ctx.set_fonts(fonts);

        // LCWO look: light background, black links/text, gray buttons
        let mut style = (*cc.egui_ctx.style()).clone();
        style.visuals = egui::Visuals::light(); // LCWO is a light-themed site
        // strong text = widgets.active.text_color() in egui 0.28
        style.visuals.widgets.active.fg_stroke = egui::Stroke::new(1.0, Color32::BLACK);
        style.visuals.override_text_color = Some(LCWO_TEXT);
        style.visuals.panel_fill = Color32::WHITE;
        style.visuals.window_fill = Color32::WHITE;
        style.visuals.extreme_bg_color = Color32::WHITE;
        style.visuals.faint_bg_color = Color32::from_rgb(0xf7, 0xf7, 0xf7);
        style.visuals.widgets.noninteractive.bg_fill = Color32::WHITE;
        style.visuals.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0, LCWO_TEXT);
        style.visuals.widgets.inactive.bg_fill = Color32::from_rgb(0xdd, 0xdd, 0xdd);
        style.visuals.widgets.inactive.fg_stroke = egui::Stroke::new(1.0, Color32::BLACK);
        style.visuals.widgets.hovered.bg_fill = Color32::from_rgb(0xe8, 0xe8, 0xe8);
        style.visuals.widgets.hovered.fg_stroke = egui::Stroke::new(1.0, Color32::BLACK);
        style.visuals.widgets.active.bg_fill = Color32::from_rgb(0xcc, 0xcc, 0xcc);
        style.visuals.selection.bg_fill = Color32::from_rgb(0xaa, 0xaa, 0xff);
        // visible input borders (LCWO textarea has a browser-style border)
        style.visuals.widgets.inactive.bg_stroke =
            egui::Stroke::new(1.0, Color32::from_gray(0x88));
        style.visuals.widgets.hovered.bg_stroke =
            egui::Stroke::new(1.0, Color32::from_gray(0x66));
        style.visuals.extreme_bg_color = Color32::from_rgb(0xfb, 0xfb, 0xfb);
        style.visuals.menu_rounding = 2.0.into();
        style.spacing.button_padding = Vec2::new(8.0, 4.0);
        style.spacing.item_spacing = Vec2::new(6.0, 4.0);
        cc.egui_ctx.set_style(style);
        // audio: one stream, three players (pa[1], pa[2], pa[3]); engines
        // adopt the real device sample rate on the first callback
        let (players, stream, audio_error) = match audio::open_stream(vec![
            Player::new(48000.0),
            Player::new(48000.0),
            Player::new(48000.0),
        ]) {
            Ok(s) => (
                vec![
                    Player::new(48000.0),
                    Player::new(48000.0),
                    Player::new(48000.0),
                ],
                Some(s),
                None,
            ),
            Err(e) => (vec![], None, Some(e)),
        };
        for p in &players {
            p.set_volume(settings.playvolume);
        }

        let mut app = App {
            settings,
            players,
            _stream: stream,
            audio_error,
            tab: 0,
            practice_text: String::new(),
            input: String::new(),
            nc: 'K',
            show_player_settings: false,
            result: None,
            space_warning: false,
            prev_ctrl: false,
            last_ctrl_tap: -10.0,
        };
        app.nc = course::KOCHCHAR[app.settings.lesson.min(40)];
        app.generate_practice_text();
        // developer self-test hooks (not used by normal users)
        match std::env::var("LCWO_SELFTEST").as_deref() {
            Ok("1") => {
                // fill with a copy containing one error, then check
                let sent: Vec<&str> = app.practice_text.split(' ').collect();
                let mut rx: Vec<String> = sent.iter().map(|g| g.to_string()).collect();
                if let Some(g) = rx.first_mut() {
                    g.replace_range(0..1, "X");
                }
                if let Some(g) = rx.last_mut() {
                    g.pop(); // one missing char
                }
                app.input = rx.join(" ");
                app.run_check();
            }
            Ok("2") => {
                app.input = app.practice_text.replace(' ', ""); // no spaces
                app.run_check();
            }
            Ok("3") => {
                app.tab = 1; // stats
            }
            Ok("4") => {
                app.tab = 2; // settings
            }
            _ => {}
        }
        app
    }

    fn params(&self) -> cw::CwParams {
        let mut p = self.settings.cw_params();
        // LCWO player(): $dly = delay_start ? delay_start : 0.1
        p.start_delay = if self.settings.delay_start > 0.0 {
            self.settings.delay_start
        } else {
            0.1
        };
        p
    }

    /// Preview players: LCWO disables prefix/suffix for them and forces a
    /// small start delay (courselesson.php).
    fn preview_params(&self) -> cw::CwParams {
        let mut p = self.params();
        p.vvv = false;
        p.start_delay = 0.1;
        p
    }

    fn player(&self, idx: usize) -> Option<&Player> {
        self.players.get(idx)
    }

    fn generate_practice_text(&mut self) {
        let s = &self.settings;
        self.practice_text = course::getgroups(
            s.cw_speed,
            s.cw_eff,
            s.lesson,
            s.duration,
            s.koch_randomlength,
            s.cw_tone_random,
        );
    }

    fn practice_play_text(&self) -> String {
        self.params().build_play_text(&self.practice_text)
    }

    fn save(&self) {
        self.settings.save();
    }

    /// courselesson.php newc(): stop the preview player, play char x13,
    /// update the "nc" display.
    fn preview_char(&mut self, c: char) {
        self.nc = c;
        let text: String = std::iter::repeat(c).take(13).collect();
        if let Some(p) = self.player(P_PREVIEW) {
            let params = self.preview_params();
            p.play(&text, &params);
        }
    }

    fn run_check(&mut self) {
        let lesson = self.settings.lesson;
        let speed = self.settings.cw_speed;
        let eff = self.settings.cw_eff;
        let sent_text = course::stripcommands(&self.practice_text);
        let rxtext = course::normalize_input(&self.input);
        let sent: Vec<String> = sent_text
            .split(' ')
            .filter(|g| !g.is_empty())
            .map(|g| g.to_string())
            .collect();
        let received: Vec<String> = rxtext
            .split(' ')
            .filter(|g| !g.is_empty())
            .map(|g| g.to_string())
            .collect();

        // LCWO checkspaces(): if the number of groups differs and the user
        // apparently forgot the spaces between groups, show the warning and
        // do not check yet.
        let input_has_spaces = rxtext.contains(' ');
        if received.len() != sent.len() && !input_has_spaces {
            self.space_warning = true;
            return;
        }
        self.space_warning = false;

        let mut diffs = Vec::new();
        let mut errs = Vec::new();
        let mut total_errors = 0usize;
        let mut groups = 0usize;
        for (i, group) in sent.iter().enumerate() {
            let rcvd = received.get(i).map(|s| s.as_str()).unwrap_or("");
            let (d, e) = check(group, rcvd);
            total_errors += e;
            groups += 1;
            diffs.push(d);
            errs.push(e);
        }

        let real = course::realspeed(&sent_text, speed, eff);
        let errpct = store::err_pct(total_errors, real.characters);
        // Levenshtein on up to 255 chars (courselesson.php)
        let sent255: String = sent_text.chars().take(255).collect();
        let rx255: String = rxtext.chars().take(255).collect();
        let lserrors = course::levenshtein(&sent255.to_uppercase(), &rx255.to_uppercase());
        let lserrpct = store::err_pct(lserrors, real.characters);
        let good = errpct < 10.0 || lserrpct < 10.0;
        let accuracy = store::accuracy_value(errpct, lserrpct);

        self.settings.add_result(lesson, speed, eff, accuracy);
        self.result = Some(CheckResult {
            sent,
            received,
            diffs,
            errs,
            total_errors,
            groups,
            characters: real.characters,
            errpct,
            lserrors,
            lserrpct,
            real,
            good,
            accuracy,
        });
        self.save();
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.handle_ctrl_double_tap(ctx);

        egui::TopBottomPanel::top("tabs").show(ctx, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.tab, 0, tr(&self.settings.lang, "tab_lesson"));
                ui.selectable_value(&mut self.tab, 1, tr(&self.settings.lang, "tab_stats"));
                ui.selectable_value(&mut self.tab, 2, tr(&self.settings.lang, "tab_settings"));
            });
            ui.add_space(2.0);
        });

        egui::CentralPanel::default().show(ctx, |ui| {
            match self.tab {
                0 => self.ui_lesson(ui),
                1 => self.ui_stats(ui),
                2 => self.ui_cwsettings(ui),
                _ => {}
            }
        });

        // repaint while playing so the progress bar moves
        if self.players.iter().any(|p| p.is_playing()) {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    }
}

impl App {
    // ---------------- lesson tab ----------------

    fn ui_lesson(&mut self, ui: &mut Ui) {
        let lang = self.settings.lang.clone();
        ui.add_space(6.0);
        self.heading1(ui, tr(&lang, "kochmethodcourse"));

        // settings row: current lesson, lesson selector, duration
        let prev_lesson = self.settings.lesson;
        let prev_duration = self.settings.duration;
        ui.horizontal(|ui| {
            ui.label(tr(&lang, "youareinlesson"));
            ui.label(RichText::new(format!("{}", self.settings.lesson)).strong());
            ui.label(tr(&lang, "of40lessons"));
            ui.add_space(16.0);
            ui.label(tr(&lang, "changetolesson"));
            ComboBox::from_id_source("lesson_select")
                .selected_text(course::lesson_label(self.settings.lesson))
                .width(120.0)
                .show_ui(ui, |ui| {
                    for i in 1..=40usize {
                        let label = course::lesson_label(i);
                        ui.selectable_value(&mut self.settings.lesson, i, label.clone());
                    }
                });
            ui.add_space(16.0);
            ui.label(tr(&lang, "changeduration"));
            ComboBox::from_id_source("duration_select")
                .selected_text(format!("{}", self.settings.duration))
                .width(44.0)
                .show_ui(ui, |ui| {
                    for i in 1..=5usize {
                        ui.selectable_value(&mut self.settings.duration, i, format!("{i}"));
                    }
                });
        });
        if self.settings.lesson != prev_lesson || self.settings.duration != prev_duration {
            // lesson/duration change -> full reset like a page load on LCWO
            self.on_lesson_changed();
        }
        ui.add_space(4.0);

        // letters of the lesson (courselesson.php "lettersinthislesson"),
        // chars 0..=lesson inclusive
        if self.settings.lesson > 1 {
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr(&lang, "lettersinthislesson")).strong());
                for k in 0..=self.settings.lesson {
                    let c = course::KOCHCHAR[k];
                    if ui.button(RichText::new(c.to_string()).strong()).clicked() {
                        self.preview_char(c);
                    }
                    ui.add_space(2.0);
                }
            });
        }

        // listen to the new character(s)
        if self.settings.lesson == 1 {
            self.heading2(
                ui,
                &format!("{} {}", tr(&lang, "listento"), tr(&lang, "charactersdual")),
            );
            ui.label(RichText::new("K, M").strong());
            ui.horizontal(|ui| {
                self.player_widget(ui, P_PREVIEW, &"KKKKKKKKKKKKKKKKKK".to_string());
                ui.add_space(12.0);
                self.player_widget(ui, P_PREVIEW2, &"MMMMMMMMMMMMMMMMMM".to_string());
            });
        } else {
            self.heading2(
                ui,
                &format!(
                    "{} {} {}",
                    tr(&lang, "listento"),
                    tr(&lang, "thenew"),
                    tr(&lang, "character")
                ),
            );
            ui.horizontal(|ui| {
                ui.label(RichText::new(self.nc.to_string()).strong().size(18.0));
                self.player_widget(ui, P_PREVIEW, &self.nc.to_string().repeat(13));
            });
        }

        // practice text section
        self.heading2(
            ui,
            &format!(
                "{} ({} {})",
                tr(&lang, "practicetext"),
                self.settings.duration,
                tr(&lang, "minute")
            ),
        );
        ui.label(
            RichText::new(store::current_parameters_line(&self.settings, &lang)).size(12.0),
        );
        ui.add_space(6.0);

        if let Some(res) = &self.result.clone() {
            self.ui_result(ui, res, &lang);
        } else {
            self.ui_practice(ui, &lang);
        }
        if self.show_player_settings {
            ui.add_space(6.0);
            self.player_settings_grid(ui);
        }
        ui.add_space(10.0);
    }

    fn on_lesson_changed(&mut self) {
        self.nc = course::KOCHCHAR[self.settings.lesson.min(40)];
        self.result = None;
        self.input.clear();
        self.space_warning = false;
        self.generate_practice_text();
        self.save();
    }

    fn ui_practice(&mut self, ui: &mut Ui, lang: &str) {
        // formatwarning only shows when checkspaces() found a mismatch
        if self.space_warning {
            egui::Frame::default()
                .fill(LCWO_WARN_BG)
                .inner_margin(6.0)
                .show(ui, |ui| {
                    ui.label(RichText::new(tr(lang, "formatwarning")).size(12.0));
                });
            ui.add_space(4.0);
        }

        ui.horizontal(|ui| {
            let ta = TextEdit::multiline(&mut self.input)
                .desired_rows(10)
                .desired_width(360.0)
                .font(TextStyle::Monospace);
            ui.add(ta);
            ui.add_space(16.0);
            ui.vertical(|ui| {
                self.player_widget(ui, P_PRACTICE, &self.practice_play_text());
                ui.add_space(8.0);
                if ui
                    .button(RichText::new(format!(" {} ", tr(lang, "checkresult"))).strong())
                    .clicked()
                {
                    self.run_check();
                }
                ui.label(RichText::new(tr(lang, "notcasesensitive")).size(11.0));
            });
        });
        ui.add_space(4.0);
        ui.label(
            RichText::new(if lang == "ru" {
                "Двойное нажатие Ctrl в поле ввода = Старт/Пауза"
            } else {
                "Double-tap Ctrl in the input field = Play/Pause"
            })
            .size(11.0)
            .weak(),
        );
    }

    fn ui_result(&mut self, ui: &mut Ui, res: &CheckResult, lang: &str) {
        ui.label(
            RichText::new(format!(
                "{} ({}/{} {}):",
                tr(lang, "result"),
                self.settings.cw_speed,
                self.settings.cw_eff,
                tr(lang, "wpm")
            ))
            .strong(),
        );
        ui.add_space(4.0);

        // results table: sent group / received group / errors (diff + count)
        egui::Grid::new("result_table")
            .spacing(Vec2::new(14.0, 3.0))
            .show(ui, |ui| {
                for name in [
                    tr(lang, "sentgroup"),
                    tr(lang, "receivedgroup"),
                    tr(lang, "errors"),
                ] {
                    ui.label(
                        RichText::new(name)
                            .strong()
                            .background_color(LCWO_TH)
                            .size(12.0),
                    );
                }
                ui.end_row();
                for i in 0..res.sent.len() {
                    ui.label(RichText::new(&res.sent[i]).font(FontId::monospace(13.0)));
                    ui.label(
                        RichText::new(res.received.get(i).cloned().unwrap_or_default())
                            .font(FontId::monospace(13.0)),
                    );
                    ui.horizontal(|ui| {
                        if let Some(d) = res.diffs.get(i) {
                            self.render_diff(ui, d);
                        }
                        ui.label(format!("{}", res.errs.get(i).cloned().unwrap_or(0)));
                    });
                    ui.end_row();
                }
            });
        ui.add_space(8.0);

        ui.label(format!(
            "{}: {} ({} {}), {} {} = {}%",
            tr(lang, "groups"),
            res.groups,
            res.characters,
            tr(lang, "characters"),
            tr(lang, "errors"),
            res.total_errors,
            res.errpct
        ));
        ui.label(format!(
            "{}: {} {} / {} {} = {} {} / {} CPM",
            tr(lang, "realspeed"),
            res.real.characters,
            tr(lang, "characters"),
            res.real.length,
            tr(lang, "seconds"),
            res.real.wpm,
            tr(lang, "wpm"),
            res.real.cpm
        ));
        ui.label(format!(
            "Levenshtein-{}: {} = {} %",
            tr(lang, "errors"),
            res.lserrors,
            res.lserrpct
        ));
        if res.good {
            ui.add_space(4.0);
            ui.label(RichText::new(tr(lang, "good")).strong().color(LCWO_GREEN));
            if self.settings.lesson < 40 {
                ui.label(tr(lang, "goodaccuracy"));
            }
        }
        ui.add_space(8.0);
        if ui
            .button(RichText::new(format!(" {} ", tr(lang, "continuetraining"))).strong())
            .clicked()
        {
            self.result = None;
            self.input.clear();
            self.space_warning = false;
            self.generate_practice_text();
        }
    }

    fn render_diff(&self, ui: &mut Ui, diff: &[(char, Diff)]) {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.horizontal(|ui| {
            for (c, d) in diff {
                let rt = match d {
                    Diff::Ok => RichText::new(c.to_string()).color(LCWO_GREEN),
                    Diff::Err => RichText::new(c.to_string()).color(LCWO_RED).underline(),
                    Diff::Miss => RichText::new(c.to_string()).color(LCWO_BLUE).italics(),
                };
                ui.label(rt.font(FontId::monospace(13.0)));
            }
        });
    }

    // ---------------- jscwlib-style player widget ----------------

    fn player_widget(&mut self, ui: &mut Ui, idx: usize, text: &str) {
        let Some(player) = self.player(idx) else {
            ui.label(RichText::new("(no audio)").weak());
            return;
        };
        let player = player.clone(); // Arc<Mutex<..>>, avoids borrow conflicts
        let params = if idx == P_PRACTICE {
            self.params()
        } else {
            self.preview_params()
        };

        ui.horizontal(|ui| {
            // stop button
            if ui.button("⏹").clicked() {
                player.stop();
            }
            // play/pause button (jscwlib playpause())
            let playing = player.is_playing();
            let pp_label = if playing { "⏸" } else { "▶" };
            if ui.button(RichText::new(pp_label).size(14.0)).clicked() {
                player.toggle(text, &params);
            }
            // progress bar (jscwlib progressbar)
            let pos = player.position_seconds();
            let total = player.total_seconds().max(0.001);
            let frac = (pos / total).clamp(0.0, 1.0) as f32;
            let pb = egui::ProgressBar::new(frac)
                .desired_width(150.0)
                .text(format!("{:.1}s / {:.1}s", pos, total));
            ui.add(pb);
            // settings gear (jscwlib btn_set)
            if ui.button("⚙").clicked() {
                self.show_player_settings = !self.show_player_settings;
            }
        });
    }

    /// The jscwlib settings popup: Speed / eff. Speed / Word space /
    /// Frequency / Edge / Volume sliders (shared, like LCWO session
    /// settings; timing changes apply on the next play, tone/volume live).
    fn player_settings_grid(&mut self, ui: &mut Ui) {
        let lang = self.settings.lang.clone();
        egui::Grid::new("player_settings")
            .spacing(Vec2::new(10.0, 3.0))
            .show(ui, |ui| {
                let s = &mut self.settings;
                ui.label(tr(&lang, "speed"));
                ui.add(
                    egui::Slider::new(&mut s.cw_speed, 5.0..=50.0)
                        .step_by(1.0)
                        .suffix(" WpM"),
                );
                ui.label(format!("{} WpM", s.cw_speed));
                ui.end_row();

                ui.label(tr(&lang, "effspeed"));
                ui.add(egui::Slider::new(&mut s.cw_eff, 0.0..=50.0).step_by(1.0));
                ui.label(if s.cw_eff > 0.0 {
                    format!("{} WpM", s.cw_eff)
                } else {
                    "(off)".to_string()
                });
                ui.end_row();

                ui.label(tr(&lang, "wordspace"));
                ui.add(egui::Slider::new(&mut s.cw_ews, 0.0..=5.0).step_by(0.1));
                ui.label(format!("{}", s.cw_ews));
                ui.end_row();

                ui.label(tr(&lang, "pitch"));
                let r = ui.add(
                    egui::Slider::new(&mut s.cw_tone, 300.0..=1500.0)
                        .step_by(1.0)
                        .suffix(" Hz"),
                );
                if r.changed() {
                    for p in &self.players {
                        p.set_freq_live(s.cw_tone);
                    }
                }
                ui.label(format!("{} Hz", s.cw_tone));
                ui.end_row();

                ui.label(tr(&lang, "edge"));
                let r = ui.add(egui::Slider::new(&mut s.q, 1.0..=25.0).step_by(1.0));
                if r.changed() {
                    for p in &self.players {
                        p.set_filter_live(s.filterfreq, s.q);
                    }
                }
                ui.label(format!("{}", s.q));
                ui.end_row();

                ui.label(tr(&lang, "volume"));
                let r = ui.add(egui::Slider::new(&mut s.playvolume, 0.0..=1.0).step_by(0.01));
                if r.changed() {
                    for p in &self.players {
                        p.set_volume(s.playvolume);
                    }
                }
                ui.label(format!("{}%", (s.playvolume * 100.0).round()));
                ui.end_row();
            });
        self.save();
    }

    // ---------------- stats tab (kochstat.php) ----------------

    fn ui_stats(&mut self, ui: &mut Ui) {
        let lang = self.settings.lang.clone();
        self.heading1(
            ui,
            format!("{} — {}", tr(&lang, "tab_stats"), tr(&lang, "kochmethodcourse")),
        );
        if self.settings.results.is_empty() {
            ui.label(tr(&lang, "nostats"));
            return;
        }
        let stats = store::lesson_stats(&self.settings.results);
        egui::Grid::new("stats_table")
            .spacing(Vec2::new(14.0, 3.0))
            .show(ui, |ui| {
                for name in [
                    tr(&lang, "lesson"),
                    tr(&lang, "attempts"),
                    tr(&lang, "minacc"),
                    tr(&lang, "avg"),
                    tr(&lang, "maxacc"),
                    tr(&lang, "first"),
                    tr(&lang, "last"),
                ] {
                    ui.label(
                        RichText::new(name)
                            .strong()
                            .background_color(LCWO_TH)
                            .size(12.0),
                    );
                }
                ui.end_row();
                for (lesson, s) in stats.iter().enumerate().skip(1) {
                    if s.attempts == 0 {
                        continue;
                    }
                    ui.label(format!("{lesson}"));
                    ui.label(format!("{}", s.attempts));
                    ui.label(format!("{:.1}%", s.min));
                    ui.label(format!("{:.1}%", s.avg));
                    ui.label(format!("{:.1}%", s.max));
                    ui.label(&s.first);
                    ui.label(&s.last);
                    ui.end_row();
                }
            });
        ui.add_space(12.0);
        ui.label(RichText::new(tr(&lang, "progress")).strong());

        let (resp, painter) = ui.allocate_painter(
            Vec2::new(ui.available_width().min(700.0), 220.0),
            Sense::hover(),
        );
        let rect = resp.rect;
        painter.rect_filled(rect, 2.0, Color32::from_rgb(0xfa, 0xfa, 0xfa));
        painter.rect_stroke(
            rect,
            2.0,
            egui::Stroke::new(1.0, Color32::from_rgb(0xaa, 0xaa, 0xaa)),
        );
        for pct in [0.0f32, 25.0, 50.0, 75.0, 100.0] {
            let y = rect.bottom() - (pct / 100.0) * rect.height();
            painter.line_segment(
                [egui::pos2(rect.left(), y), egui::pos2(rect.right(), y)],
                egui::Stroke::new(1.0, Color32::from_rgb(0xdd, 0xdd, 0xdd)),
            );
            painter.text(
                egui::pos2(rect.left() + 4.0, y - 10.0),
                egui::Align2::LEFT_TOP,
                format!("{pct:.0}%"),
                FontId::proportional(10.0),
                Color32::from_rgb(0x88, 0x88, 0x88),
            );
        }
        // accuracy over attempts, colored per lesson
        let results = &self.settings.results;
        let n = results.len();
        let colors = [
            Color32::from_rgb(0x33, 0x66, 0xcc),
            Color32::from_rgb(0xcc, 0x33, 0x33),
            Color32::from_rgb(0x33, 0xaa, 0x55),
            Color32::from_rgb(0xaa, 0x66, 0x22),
            Color32::from_rgb(0x77, 0x33, 0xaa),
        ];
        for (idx, r) in results.iter().enumerate() {
            let x = if n > 1 {
                rect.left() + 20.0 + (idx as f32 / (n - 1) as f32) * (rect.width() - 40.0)
            } else {
                rect.center().x
            };
            let y = rect.bottom() - (r.accuracy.clamp(0.0, 100.0) as f32 / 100.0) * rect.height();
            let col = colors[(r.lesson as usize) % colors.len()];
            painter.circle_filled(egui::pos2(x, y), 3.0, col);
        }
        ui.add_space(6.0);
        ui.label(
            RichText::new(format!("{}: {}", tr(&lang, "attempts"), self.settings.results.len()))
                .size(12.0),
        );
    }

    // ---------------- cwsettings tab ----------------

    fn ui_cwsettings(&mut self, ui: &mut Ui) {
        let lang = self.settings.lang.clone();
        self.heading1(ui, tr(&lang, "tab_settings"));
        egui::Grid::new("cwsettings")
            .spacing(Vec2::new(12.0, 5.0))
            .show(ui, |ui| {
                let s = &mut self.settings;
                ui.label(tr(&lang, "language"));
                ComboBox::from_id_source("lang_select")
                    .selected_text(if s.lang == "ru" { "Русский" } else { "English" })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut s.lang, "ru".into(), "Русский");
                        ui.selectable_value(&mut s.lang, "en".into(), "English");
                    });
                ui.end_row();

                ui.label(tr(&lang, "speed"));
                ui.add(
                    egui::Slider::new(&mut s.cw_speed, 5.0..=50.0)
                        .step_by(1.0)
                        .suffix(" WpM"),
                );
                ui.end_row();

                ui.label(tr(&lang, "effspeed"));
                ui.add(egui::Slider::new(&mut s.cw_eff, 0.0..=50.0).step_by(1.0));
                ui.end_row();

                ui.label(tr(&lang, "wordspace"));
                ui.add(egui::Slider::new(&mut s.cw_ews, 0.0..=5.0).step_by(0.1));
                ui.end_row();

                ui.label(tr(&lang, "pitch"));
                let r = ui.add(
                    egui::Slider::new(&mut s.cw_tone, 300.0..=1500.0)
                        .step_by(1.0)
                        .suffix(" Hz"),
                );
                if r.changed() {
                    for p in &self.players {
                        p.set_freq_live(s.cw_tone);
                    }
                }
                ui.end_row();

                ui.label(tr(&lang, "edge"));
                let r = ui.add(egui::Slider::new(&mut s.q, 1.0..=25.0).step_by(1.0));
                if r.changed() {
                    for p in &self.players {
                        p.set_filter_live(s.filterfreq, s.q);
                    }
                }
                ui.end_row();

                ui.label(tr(&lang, "volume"));
                let r = ui.add(egui::Slider::new(&mut s.playvolume, 0.0..=1.0).step_by(0.01));
                if r.changed() {
                    for p in &self.players {
                        p.set_volume(s.playvolume);
                    }
                }
                ui.end_row();

                ui.label(tr(&lang, "tonerandom"));
                ui.checkbox(&mut s.cw_tone_random, "");
                ui.end_row();

                ui.label(tr(&lang, "randomlength"));
                ui.add(egui::Slider::new(&mut s.koch_randomlength, 0..=18usize));
                ui.end_row();

                ui.label(tr(&lang, "vvv"));
                ui.checkbox(&mut s.vvv, "");
                ui.end_row();

                ui.label(tr(&lang, "delaystart"));
                ui.add(egui::Slider::new(&mut s.delay_start, 0.0..=5.0).step_by(0.1).suffix(" s"));
                ui.end_row();
            });
        ui.add_space(8.0);
        ui.label(
            RichText::new(store::current_parameters_line(&self.settings, &lang)).size(12.0),
        );
        if let Some(err) = &self.audio_error {
            ui.add_space(8.0);
            ui.label(RichText::new(format!("Audio: {err}")).color(LCWO_RED));
        }
        self.save();
    }

    // ---------------- helpers ----------------

    fn heading1(&self, ui: &mut Ui, text: impl Into<String>) {
        ui.label(RichText::new(text.into()).size(20.0).strong());
        ui.add(egui::Separator::default().grow(0.0));
        ui.add_space(2.0);
    }

    fn heading2(&self, ui: &mut Ui, text: &str) {
        ui.add_space(4.0);
        ui.label(RichText::new(text).size(16.0).strong());
        ui.add(egui::Separator::default().grow(0.0));
        ui.add_space(2.0);
    }

    fn handle_ctrl_double_tap(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        let ctrl = ctx.input(|i| i.modifiers.ctrl);
        let mut tap = false;
        if ctrl && !self.prev_ctrl {
            tap = true;
        }
        self.prev_ctrl = ctrl;
        if tap {
            if now - self.last_ctrl_tap < 0.5 {
                // toggle the practice player (courselesson.php playpause(3))
                if let Some(p) = self.player(P_PRACTICE) {
                    let text = self.practice_play_text();
                    let params = self.params();
                    p.toggle(&text, &params);
                }
                self.last_ctrl_tap = -10.0;
            } else {
                self.last_ctrl_tap = now;
            }
        }
    }
}

fn main() {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("LCWO Course RS — Курс Коха (40 уроков)")
            .with_inner_size(egui::vec2(1100.0, 820.0))
            .with_min_inner_size(egui::vec2(760.0, 560.0)),
        ..Default::default()
    };
    eframe::run_native(
        "lcwo-course-rs",
        options,
        Box::new(|cc| Ok(Box::new(App::new(cc)))),
    )
    .expect("eframe failed");
}

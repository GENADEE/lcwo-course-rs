//! Persistence of settings and lesson results (lcwo_users + lcwo_lessonresults
//! equivalents), stored as JSON next to the executable.

use crate::course;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LessonResult {
    pub lesson: usize,
    pub speed: f64,
    pub eff: f64,
    pub accuracy: f64,
    /// "YYYY-MM-DD HH:MM" local time (LCWO stores a timestamp)
    pub time: String,
}

/// LCWO session/user settings relevant to the course lesson.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Settings {
    /// interface language: "ru" | "en" (LCWO locale strings)
    pub lang: String,
    /// koch_lesson (1..40)
    pub lesson: usize,
    /// koch_duration (1..5 minutes)
    pub duration: usize,
    /// cw_speed (character speed, WpM)
    pub cw_speed: f64,
    /// cw_eff (effective speed, WpM; 0 = off)
    pub cw_eff: f64,
    /// cw_ews (extra word spacing)
    pub cw_ews: f64,
    /// cw_tone (Hz)
    pub cw_tone: f64,
    /// cw_tone_random (|f500..900 per group)
    pub cw_tone_random: bool,
    /// koch_randomlength: 0 = weighted random 2..7, other = fixed length
    pub koch_randomlength: usize,
    /// vvv: send "vvv = " prefix and " +" suffix
    pub vvv: bool,
    /// delay_start (seconds, LCWO default 0.1)
    pub delay_start: f64,
    /// player volume 0..1 (jscwlib playvolume)
    pub playvolume: f64,
    /// jscwlib "Edge" (filter Q, 1..25)
    pub q: f64,
    /// filter cutoff of the keyed tone (jscwlib default 500 Hz)
    pub filterfreq: f64,
    /// whether the audio device could be opened
    #[serde(default = "default_true")]
    pub audio_enabled: bool,
    /// lesson results (lcwo_lessonresults)
    #[serde(default)]
    pub results: Vec<LessonResult>,
}

fn default_true() -> bool {
    true
}

impl Default for Settings {
    fn default() -> Self {
        // LCWO defaults (db/lcwo_schema.sql lcwo_users table)
        Settings {
            lang: "ru".into(),
            lesson: 1,
            duration: 1,
            cw_speed: 20.0,
            cw_eff: 15.0,
            cw_ews: 0.0,
            cw_tone: 800.0,
            cw_tone_random: false,
            koch_randomlength: 5,
            vvv: false,
            delay_start: 0.1,
            playvolume: 1.0,
            q: 10.0,
            filterfreq: 500.0,
            audio_enabled: true,
            results: Vec::new(),
        }
    }
}

impl Settings {
    pub fn cw_params(&self) -> crate::cw::CwParams {
        crate::cw::CwParams {
            wpm: self.cw_speed,
            eff: self.cw_eff,
            ews: self.cw_ews,
            freq: self.cw_tone,
            playvolume: self.playvolume,
            filterfreq: self.filterfreq,
            q: self.q,
            real: false,
            vvv: self.vvv,
            start_delay: self.delay_start,
            ..Default::default()
        }
    }
}

fn config_path() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            return dir.join("lcwo-course.json");
        }
    }
    PathBuf::from("lcwo-course.json")
}

impl Settings {
    pub fn load() -> Settings {
        let path = config_path();
        if let Ok(data) = std::fs::read(&path) {
            match serde_json::from_slice::<Settings>(&data) {
                Ok(s) => return s,
                Err(e) => eprintln!("settings parse error ({e}); using defaults"),
            }
        }
        Settings::default()
    }

    pub fn save(&self) {
        let path = config_path();
        if let Ok(data) = serde_json::to_vec_pretty(self) {
            let _ = std::fs::write(&path, data);
        }
    }

    pub fn add_result(&mut self, lesson: usize, speed: f64, eff: f64, accuracy: f64) {
        let time = chrono::Local::now().format("%Y-%m-%d %H:%M").to_string();
        self.results.push(LessonResult {
            lesson,
            speed,
            eff,
            accuracy,
            time,
        });
        // keep the file bounded: LCWO keeps everything, but 10000 entries is plenty
        if self.results.len() > 10000 {
            self.results.drain(0..self.results.len() - 10000);
        }
        self.save();
    }
}

/// Port of the kochstat.php aggregation: per-lesson attempts/min/avg/max and
/// first/last attempt time.
#[derive(Default, Clone, Debug)]
pub struct LessonStat {
    pub attempts: usize,
    pub min: f64,
    pub max: f64,
    pub avg: f64,
    pub first: String,
    pub last: String,
}

pub fn lesson_stats(results: &[LessonResult]) -> Vec<LessonStat> {
    let mut out = vec![LessonStat::default(); 41];
    for r in results {
        if r.lesson == 0 || r.lesson > 40 {
            continue;
        }
        let s = &mut out[r.lesson];
        if s.attempts == 0 {
            s.min = r.accuracy;
            s.max = r.accuracy;
            s.first = r.time.clone();
        } else {
            if r.accuracy < s.min {
                s.min = r.accuracy;
            }
            if r.accuracy > s.max {
                s.max = r.accuracy;
            }
        }
        s.avg += r.accuracy;
        s.attempts += 1;
        s.last = r.time.clone();
    }
    for s in out.iter_mut() {
        if s.attempts > 0 {
            s.avg /= s.attempts as f64;
        }
    }
    out
}

/// The accuracy value stored by courselesson.php:
/// 100 - min(errpct, lserrpct) (clamped at 100).
pub fn accuracy_value(errpct: f64, lserrpct: f64) -> f64 {
    (100.0 - errpct.min(lserrpct)).max(0.0)
}

/// Clamp of LCWO's error percentage: intval(1000*err/chars)/10, max 100.
pub fn err_pct(errors: usize, characters: usize) -> f64 {
    if characters == 0 {
        return 0.0;
    }
    let v = ((1000.0 * errors as f64 / characters as f64) as usize) as f64 / 10.0;
    v.min(100.0)
}

/// Locale strings of lcwo.net (db/lcwo_texts.sql), exact EN/RU texts.
pub fn tr(lang: &str, name: &str) -> &'static str {
    // helper returning static str; composed below
    let (ru, en) = string_pair(name);
    if lang == "ru" {
        ru
    } else {
        en
    }
}

fn string_pair(name: &str) -> (&'static str, &'static str) {
    match name {
        "kochmethodcourse" => ("CW курс по методу Коха", "Koch Method CW Course"),
        "youareinlesson" => ("Сейчас Вы на уроке", "You are currently on lesson"),
        "of40lessons" => ("из 40 уроков.", "of 40 total lessons."),
        "changetolesson" => ("Перейти к уроку:", "Change to lesson"),
        "changeduration" => ("Длительность, минут:", "Change duration (min)"),
        "lettersinthislesson" => ("Буквы в данном уроке:", "Letters in this lesson"),
        "clickoncharactertohear" => (
            "выберите символ для прослушивания",
            "click on a character to hear it",
        ),
        "listento" => ("Прослушать", "Listen to"),
        "thenew" => ("новый", "the new"),
        "charactersdual" => ("символы", "characters"),
        "character" => ("Символ", "Character"),
        "practicetext" => ("Тренировочная радиограмма", "Practice Text"),
        "minute" => ("мин", "min"),
        "checkresult" => ("Проверить результат", "Check Result"),
        "notcasesensitive" => ("* без учета регистра", "not case sensitive"),
        "result" => ("Результат", "Result"),
        "sentgroup" => ("Передано групп", "Sent Group"),
        "receivedgroup" => ("Принято Групп", "Received Group"),
        "errors" => ("Ошибки", "Errors"),
        "groups" => ("Группы", "Groups"),
        "characters" => ("символов", "characters"),
        "realspeed" => ("Реальная скорость", "Real speed"),
        "seconds" => ("секунд", "seconds"),
        "good" => ("Хорошо!", "Good!"),
        "goodaccuracy" => (
            "Ваша точность лучше, чем 90%. Вы, возможно, хотите перейти к следующему уроку?",
            "Your accuracy is better than 90%. You may want to try the next lesson!",
        ),
        "continuetraining" => ("Новая попытка", "Continue Training"),
        "formatwarning" => (
            "Внимание: количество переданных групп отличается от введенного текста. Проверьте, пожалуйста, внимательно текст и убедитесь, что после каждой группы стоит пробел (например, «MMKMK MMKKM», а не «MMKMKMMKKM»). После исправления текста просто нажмите кнопку отправки снова.",
            "Warning: The number of groups sent was different from the text which you entered. Please carefully review your text, in particular make sure that you place a space behind each group, e.g. enter \"MMKMK MMKKM\", not \"MMKMKMMKKM\". After editing your text, just press the submit button again.",
        ),
        "wpm" => ("WPM", "wpm"),
        "newattempt" => ("Новая попытка", "New attempt."),
        "playpause" => ("Старт/Пауза", "Play/Pause"),
        "tab_lesson" => ("Урок", "Lesson"),
        "tab_stats" => ("Статистика", "Statistics"),
        "tab_settings" => ("Настройки CW", "CW Settings"),
        "currentparameters" => ("Текущие параметры", "Current parameters"),
        "speed" => ("Скорость", "Speed"),
        "effspeed" => ("Эфф. скорость", "eff. Speed"),
        "wordspace" => ("Доп. интервал", "Word space"),
        "pitch" => ("Тон", "Frequency"),
        "volume" => ("Громкость", "Volume"),
        "edge" => ("Срез", "Edge"),
        "tonerandom" => ("Случайный тон для каждой группы", "Random tone for each group"),
        "randomlength" => (
            "Длина групп (0 = случайно 2-7)",
            "Length of character groups (0 = random 2-7)",
        ),
        "vvv" => ("Посылать VVV перед каждой передачей", "Send VVV before each transmission"),
        "delaystart" => ("Задержка начала передачи, сек", "Delay before transmission starts, sec"),
        "language" => ("Язык интерфейса", "Interface language"),
        "nostats" => ("Пока нет результатов. Пройдите урок, чтобы увидеть статистику.", "No results yet. Complete a lesson to see statistics."),
        "lesson" => ("Урок", "Lesson"),
        "attempts" => ("Попыток", "Attempts"),
        "avg" => ("Средняя", "Avg"),
        "first" => ("Первая", "First"),
        "last" => ("Последняя", "Last"),
        "accuracy" => ("Точность", "Accuracy"),
        "minacc" => ("Мин", "Min"),
        "maxacc" => ("Макс", "Max"),
        "progress" => ("Прогресс точности по попыткам", "Accuracy progress over attempts"),
        "stop" => ("Стоп", "Stop"),
        _ => ("", ""),
    }
}

/// Format the currentparameters() line (cwsettings.php equivalent).
pub fn current_parameters_line(s: &Settings, lang: &str) -> String {
    let eff_disp = if s.cw_eff > 0.0 && s.cw_eff < s.cw_speed {
        format!("{}/{}", s.cw_speed, s.cw_eff)
    } else {
        format!("{}", s.cw_speed)
    };
    if lang == "ru" {
        format!(
            "Скорость: {} CPM / {} WPM — Эфф. скорость: {} WPM — Тон: {} Гц — Доп. интервал: {} — Задержка: {} сек",
            s.cw_speed * 5.0,
            s.cw_speed,
            eff_disp,
            s.cw_tone,
            s.cw_ews,
            s.delay_start
        )
    } else {
        format!(
            "Speed: {} CPM / {} WPM - eff. speed: {} WPM - Tone: {} Hz - EWS: {} - Delay: {} s",
            s.cw_speed * 5.0,
            s.cw_speed,
            eff_disp,
            s.cw_tone,
            s.cw_ews,
            s.delay_start
        )
    }
}

/// "N - chars" items of the lesson selector (courselesson.php dropdown).
pub fn lesson_items() -> Vec<String> {
    (1..=40).map(course::lesson_label).collect()
}

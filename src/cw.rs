//! Exact Rust port of the jscwlib CW engine (v0.3.x, by Fabian Kurz DJ5CW,
//! https://fkurz.net/ham/jscwlib.html) as used by lcwo.net.
//!
//! The timing formulas, event generation and quirks (word-space handling,
//! prosign timing, `|f` changing both oscillator *and* filter, the extra 2
//! dotlen inside the word space) are ported 1:1 from the JavaScript source
//! so that the produced audio matches LCWO.

use crate::morse_tables::js_alphabet;

/// Element lengths in dot units (jscwlib `el_len`).
fn el_len(el: char) -> f64 {
    match el {
        '.' => 1.0,
        '-' => 3.0,
        ' ' => 1.0,
        _ => 1.0,
    }
}

/// Player parameters, mirroring the jscwlib object fields and defaults.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct CwParams {
    /// Character speed, WpM (`this.wpm`).
    pub wpm: f64,
    /// Effective (Farnsworth) speed, WpM; 0 = off (`this.eff`).
    pub eff: f64,
    /// Extra word spacing multiplier (`this.ews`, 0..5).
    pub ews: f64,
    /// Tone frequency in Hz (`this.freq`).
    pub freq: f64,
    /// Master volume 0..1 (`this.playvolume`).
    pub playvolume: f64,
    /// Low-pass filter cutoff of the keyed tone (`biquadFilter.frequency`).
    pub filterfreq: f64,
    /// Filter Q / "Edge" slider (`this.q`, 1..25). Web Audio interprets Q
    /// in dB for lowpass filters: linear Q = 10^(q/20).
    pub q: f64,
    /// Send "real" characters instead of PARIS timing (`this.real`).
    pub real: bool,
    /// Prepend `vvv = ` and append ` +` (`this.vvv`, LCWO enablePS).
    pub vvv: bool,
    /// Delay in seconds before the text starts (`this.startDelay`).
    pub start_delay: f64,
    /// Transmission prefix / suffix (jscwlib defaults).
    pub prefix: String,
    pub suffix: String,
}

impl Default for CwParams {
    fn default() -> Self {
        CwParams {
            wpm: 20.0,
            eff: 0.0,
            ews: 0.0,
            freq: 600.0,
            playvolume: 1.0,
            filterfreq: 500.0,
            q: 10.0,
            real: false,
            vvv: false,
            start_delay: 0.0,
            prefix: "vvv = ".into(),
            suffix: " +".into(),
        }
    }
}

/// One scheduled keying event. Mirrors the Web Audio call
/// `gainNode.gain.setValueAtTime(v, t)` (hard keying; the low-pass filter
/// smooths the transitions, exactly like on LCWO).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GainEvent {
    /// Time in seconds from playback start.
    pub t: f64,
    /// 0 = key up, >0 = key down (value = jscwlib `this.volume`).
    pub v: f64,
}

/// Tone frequency change event (from `|fXXX` text commands).
#[derive(Clone, Copy, Debug)]
pub struct FreqEvent {
    pub t: f64,
    pub f: f64,
}

/// Character highlight event (`onCharacterPlay` equivalent).
#[derive(Clone, Debug)]
pub struct CharEvent {
    pub t: f64,
    pub c: char,
}

#[derive(Debug, Default)]
pub struct GenResult {
    pub gains: Vec<GainEvent>,
    pub freqs: Vec<FreqEvent>,
    pub chars: Vec<CharEvent>,
    /// Equivalent PARIS speed (`this.paris`).
    pub paris: f64,
    /// Total length in seconds (unrescaled `time`, like the JS return value).
    pub length: f64,
    /// Start/end of the actual text (excluding prefix/suffix) when vvv is on.
    pub text_start: f64,
    pub text_end: f64,
}

/// Derived timing values (`this.calcSpeed()`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Speed {
    pub dotlen: f64,
    pub effdotlen: f64,
    pub fwdotlen: f64,
    pub letterspace: f64,
    /// wordspace MINUS letterspace (jscwlib semantics: each letter already
    /// adds a letterspace, so the word space branch adds this on top).
    pub wordspace: f64,
}

/// Port of jscwlib `calcSpeed()`.
pub fn calc_speed(wpm: f64, eff: f64, real: bool) -> Speed {
    let mut eff = eff;
    if eff > wpm {
        eff = wpm;
    }
    // real speed (not PARIS) => no Farnsworth timing, eff = char speed
    if real || eff == 0.0 {
        eff = wpm;
    }
    let dotlen = 1.2 / wpm;
    let effdotlen = 1.2 / eff;
    // stretch all pauses by this magic formula (fitted to a measured set :)
    // to get a good match. One day DJ5CW will do the proper math!
    let stretch = 2.5 - 1.5 / (wpm / eff).powf(1.25);
    let fwdotlen = effdotlen * stretch;
    Speed {
        dotlen,
        effdotlen,
        fwdotlen,
        letterspace: 3.0 * fwdotlen,
        wordspace: 7.0 * fwdotlen - 3.0 * fwdotlen,
    }
}

impl CwParams {
    pub fn calc_speed(&self) -> Speed {
        calc_speed(self.wpm, self.eff, self.real)
    }

    /// Port of jscwlib `gen_morse_timing(c, time)`.
    /// Returns the time after the character (including symbol space).
    fn gen_morse_timing(&self, c: char, time: f64, sp: &Speed, volume: f64, out: &mut GenResult) -> f64 {
        let mut time = time;
        let l: Vec<char> = match js_alphabet(c) {
            Some(s) => s.chars().collect(),
            None => {
                // "Don't know CW for character" -> treated like a word space
                vec![' ']
            }
        };
        for &el in &l {
            if el != ' ' {
                out.gains.push(GainEvent { t: time, v: volume });
            }
            time += sp.dotlen * el_len(el);
            out.gains.push(GainEvent { t: time, v: 0.0 });
            // symbol space
            time += sp.dotlen;
        }
        time
    }

    /// Port of jscwlib `gen_morse_events(text)`.
    pub fn gen_morse_events(&self, text: &str) -> GenResult {
        let mut out = GenResult::default();
        let mut time = self.start_delay;
        out.text_start = time;
        out.text_end = f64::MAX;

        // mutable engine state (JS mutates this.wpm / this.eff / this.ews /
        // this.volume when the corresponding |commands appear in the text)
        let mut wpm = self.wpm;
        let mut eff = self.eff;
        let mut ews = self.ews;
        let mut volume = 0.5; // jscwlib default this.volume
        let mut sp = calc_speed(wpm, eff, self.real);

        let text: Vec<char> = text.to_lowercase().chars().collect();
        let prefix_len = self.prefix.chars().count();
        let suffix_len = self.suffix.chars().count();
        let char_count = text.len();

        // number of actual characters (not including control sequences)
        let mut nc = 0usize;
        let mut i = 0usize;
        let mut prosign = false;

        while i < char_count {
            let c = text[i];
            if c == '|' {
                // text command: |fXXX |wXX |eXX |zXX |vX |SXXXX
                i += 1;
                let cmd = text.get(i).copied().unwrap_or(' ');
                i += 1;
                let mut arg = String::new();
                while i < char_count && text[i] != ' ' {
                    arg.push(text[i]);
                    i += 1;
                }
                match cmd {
                    'f' => {
                        if let Ok(f) = arg.parse::<f64>() {
                            out.freqs.push(FreqEvent { t: time, f });
                        }
                    }
                    'w' => {
                        if let Ok(w) = arg.parse::<f64>() {
                            if w > 1.0 {
                                wpm = w;
                                sp = calc_speed(wpm, eff, self.real);
                            }
                        }
                    }
                    'e' => {
                        if let Ok(e) = arg.parse::<f64>() {
                            eff = e;
                            sp = calc_speed(wpm, eff, self.real);
                        }
                    }
                    'z' => {
                        // |W => extra word spacing (setText maps |W -> |z)
                        if let Ok(w) = arg.parse::<f64>() {
                            ews = w;
                            sp = calc_speed(wpm, eff, self.real);
                        }
                    }
                    'v' => {
                        if let Ok(v) = arg.parse::<f64>() {
                            volume = v / 100.0;
                        }
                    }
                    's' => {
                        if let Ok(ms) = arg.parse::<f64>() {
                            time += ms / 1000.0;
                        }
                    }
                    _ => {}
                }
            } else if c == '<' {
                prosign = true;
            } else if c == '>' {
                prosign = false;
                time += 2.0 * sp.dotlen;
            } else if c != ' ' {
                let ti_end = self.gen_morse_timing(c, time, &sp, volume, &mut out);
                out.chars.push(CharEvent { t: time, c });
                time = ti_end;
                if !prosign {
                    time += sp.letterspace;
                } else {
                    time += sp.dotlen;
                }
                nc += 1;
            } else {
                // word space
                if nc == 0 {
                    // text starts with a word space: add the letter space the
                    // previous (nonexistent) letter would have added
                    time += sp.letterspace;
                }
                let ti_end = self.gen_morse_timing(c, time, &sp, volume, &mut out);
                out.chars.push(CharEvent { t: time, c });
                time = ti_end;
                // NOTE: wordspace is wordspace-minus-letterspace; this
                // compensates the letterspace added after each letter
                time += sp.wordspace;
                if ews > 0.0 {
                    time += (sp.wordspace + sp.letterspace) * ews;
                }
            }

            // is the prefix over?
            if self.vvv && i == prefix_len.saturating_sub(1) {
                out.text_start = time;
            }
            // is the suffix beginning?
            if self.vvv && i + suffix_len == char_count {
                out.text_end = time;
            } else if !self.vvv && i == char_count.saturating_sub(1) {
                out.text_end = time;
            }
            i += 1;
        }

        out.length = time;
        out.text_end = if out.text_end == f64::MAX { time } else { out.text_end };

        // real characters requested, not PARIS: multiply the PARIS timing by
        // a factor so that `nc` characters are sent at real char speed
        if self.real && !out.gains.is_empty() {
            let l = out.gains.last().unwrap().t;
            let real = nc as f64 / (l / 60.0) / 5.0;
            let mult = wpm / real;
            for g in &mut out.gains {
                g.t /= mult;
            }
            for f in &mut out.freqs {
                f.t /= mult;
            }
            for c in &mut out.chars {
                c.t /= mult;
            }
            out.paris = wpm * mult;
            out.text_start /= mult;
            out.text_end /= mult;
        } else {
            out.paris = eff;
        }

        out
    }

    /// LCWO's `player()` for PL_JSCWLIB: prefix/suffix come from the player
    /// settings (`enablePS`) rather than the text itself.
    pub fn build_play_text(&self, text: &str) -> String {
        if self.vvv {
            format!("{}{}{}", self.prefix, text, self.suffix)
        } else {
            text.to_string()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p() -> CwParams {
        CwParams {
            start_delay: 0.0,
            ..Default::default()
        }
    }

    #[test]
    fn test_calc_speed_paris_20() {
        let s = p().calc_speed();
        assert!((s.dotlen - 0.06).abs() < 1e-9);
        // eff=0 => farnsworth off, fwdotlen == effdotlen == dotlen
        assert!((s.fwdotlen - 0.06).abs() < 1e-9);
        assert!((s.letterspace - 0.18).abs() < 1e-9);
        assert!((s.wordspace - 0.24).abs() < 1e-9);
    }

    #[test]
    fn test_paris_wpm_measurement() {
        // "PARIS " x 20 with the jscwlib event engine. NOTE: jscwlib adds a
        // symbol space after the LAST element of every character, so a word
        // measures 57 dot units here instead of the classic 50 (P=12, A=6,
        // R=8, I=4, S=6 + 5 letterspaces + space 2d+ws4d). This quirk is
        // ported 1:1 from the JavaScript source.
        let text = "PARIS ".repeat(20);
        let r = p().gen_morse_events(&text);
        let s = p().calc_speed();
        let nc = r.chars.iter().filter(|e| e.c != ' ').count() as f64;
        assert_eq!(nc, 100.0);
        assert!((r.length - 20.0 * 57.0 * s.dotlen).abs() < 1e-9, "len={}", r.length);
        let wpm = 12.0 * nc / r.length;
        assert!((wpm - 1200.0 / (20.0 * 57.0 * s.dotlen)).abs() < 1e-9);
        assert!((wpm - 17.54386).abs() < 0.01, "wpm={wpm}");
    }

    #[test]
    fn test_k_timing() {
        // K = "-.-" at 20 WpM: dash(4d)+dot(2d)+dash(4d) + letterspace(3d)
        let r = p().gen_morse_events("K");
        assert_eq!(r.gains.len(), 6); // 3 on + 3 off
        assert!((r.length - 13.0 * 0.06).abs() < 1e-9, "len={}", r.length);
        assert!((r.gains[0].t - 0.0).abs() < 1e-12 && r.gains[0].v > 0.0);
        assert!((r.gains[1].t - 3.0 * 0.06).abs() < 1e-9 && r.gains[1].v == 0.0);
    }

    #[test]
    fn test_farnsworth_stretch() {
        let s = calc_speed(20.0, 10.0, false);
        let stretch = 2.5 - 1.5 / (2.0_f64).powf(1.25);
        assert!((s.fwdotlen - 0.12 * stretch).abs() < 1e-9);
        assert!((s.letterspace - 3.0 * 0.12 * stretch).abs() < 1e-9);
    }

    #[test]
    fn test_word_space_quirk() {
        // "A B" at 20 WpM: A: (2d+4d)+ls(3d) = 9d; " ": 2d + ws(4d) = 6d;
        // B "-...": (4d+2d+2d+2d)+ls(3d) = 13d -> total 28d = 1.68 s
        let r = p().gen_morse_events("A B");
        assert_eq!(r.gains.len(), 13);
        assert!((r.length - 28.0 * 0.06).abs() < 1e-9, "len={}", r.length);
    }

    #[test]
    fn test_prosign() {
        // <SK>: S(6d)+1d(prosign gap) + K(10d)+1d + 2d after '>' = 20d
        let r = p().gen_morse_events("<SK>");
        assert!((r.length - 20.0 * 0.06).abs() < 1e-9, "len={}", r.length);
    }

    #[test]
    fn test_real_speed_rescale() {
        let mut pp = p();
        pp.real = true;
        pp.wpm = 20.0;
        let r = pp.gen_morse_events("EE");
        // PARIS "EE" (incl. the letterspace between chars!): on@0 off@.06,
        // second E on@.30 off@.36 (last gain t = 0.36)
        // real = 2/(0.36/60)/5 = 66.67 wpm, mult = 20/66.67 = 0.3
        assert!((r.gains.last().unwrap().t - 1.2).abs() < 1e-6);
        assert!((r.paris - 6.0).abs() < 1e-6);
        // length stays unrescaled like the JS return value
        // (last sym space 0.42 + letterspace = 0.60)
        assert!((r.length - 0.60).abs() < 1e-9, "len={}", r.length);
    }

    #[test]
    fn test_prefix_suffix_vvv() {
        let mut pp = p();
        pp.vvv = true;
        let r = pp.gen_morse_events(&pp.build_play_text("K"));
        // text_start = time after the prefix "vvv = " (measured 4.08 s)
        assert!((r.text_start - 4.08).abs() < 1e-9);
        // prefix 6 chars (v,v,v,space,=,space) + K + suffix 2 (space,+)
        assert_eq!(r.chars.len(), 9);
    }
}

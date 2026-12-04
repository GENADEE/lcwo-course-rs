//! Exact Rust port of the lcwo.net course-lesson logic (inc/functions.php,
//! inc/courselesson.php): Koch character sequence, weighted random group
//! generation, realspeed() trimming, Levenshtein-based answer checking.

use crate::morse_tables::php_morsecode;
use std::sync::Mutex;

/// The Koch sequence of lcwo.net (inc/functions.php `$kochchar`):
/// lesson i introduces `KOCHCHAR[i]` (lesson 1 = K, M).
pub const KOCHCHAR: [char; 41] = [
    'K', 'M', 'U', 'R', 'E', 'S', 'N', 'A', 'P', 'T', 'L', 'W', 'I', '.', 'J', 'Z', '=', 'F', 'O',
    'Y', ',', 'V', 'G', '5', '/', 'Q', '9', '2', 'H', '3', '8', 'B', '?', '4', '7', 'C', '1', 'D',
    '6', '0', 'X',
];

/// Labels of the lessons in the dropdown ("1 - K, M", "2 - U", ...).
pub fn lesson_label(lesson: usize) -> String {
    if lesson == 1 {
        "1 - K, M".to_string()
    } else {
        format!("{} - {}", lesson, KOCHCHAR[lesson])
    }
}

/// Port of PHP `weightedrand1()` (group length 2..7, weighted).
pub fn weightedrand1() -> usize {
    let k = uniform_int(1, 18);
    if k < 3 {
        2
    } else if k < 6 {
        3
    } else if k < 10 {
        4
    } else if k < 14 {
        5
    } else if k < 17 {
        6
    } else {
        7
    }
}

/// Port of PHP `weightedrand2($lesson)` (Koch letter weighting: newer
/// letters are picked more often).
pub fn weightedrand2(lesson: usize) -> usize {
    if lesson <= 9 {
        return uniform_int(0, lesson as i64) as usize;
    }
    let lesson = lesson as i64 + 1;
    let mut val;
    loop {
        let m = (lesson as f64) * 1.5;
        // mt_rand(0, m*m) inclusive
        val = (uniform_int(0, (m * m) as i64) as f64).sqrt();
        val -= lesson as f64 * 0.5;
        if val >= 0.0 {
            break;
        }
    }
    let mut val = val as i64;
    if val > lesson - 1 {
        val = lesson - 1;
    }
    val as usize
}

/// Simple uniform integer RNG inclusive on both ends (like PHP rand()).
/// xorshift64* seeded from the system clock — no external crates needed.
pub fn uniform_int(lo: i64, hi: i64) -> i64 {
    static RNG: Mutex<Option<u64>> = Mutex::new(None);
    let mut g = RNG.lock().unwrap();
    let mut state = match *g {
        Some(s) => s,
        None => {
            let seed = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos() as u64)
                .unwrap_or(0x9E3779B97F4A7C15)
                ^ (std::process::id() as u64) << 32;
            seed | 1
        }
    };
    // xorshift64*
    state ^= state >> 12;
    state ^= state << 25;
    state ^= state >> 27;
    *g = Some(state);
    let r = state.wrapping_mul(0x2545F4914F6CDD1D);
    let span = (hi - lo + 1).max(1) as u64;
    lo + (r % span) as i64
}

/// Port of PHP `stripcommands()` (removes |f800 style commands and VVV/AR).
pub fn stripcommands(text: &str) -> String {
    // preg_replace('/\s+\|[fewFEWST][0-9]+/', ' ', $text)
    let mut s = String::new();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    let mut pending_ws = false;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            pending_ws = true;
            i += 1;
            continue;
        }
        if pending_ws && c == '|' && i + 1 < chars.len() {
            let cmd = chars[i + 1].to_ascii_lowercase();
            if "fewst".contains(cmd) {
                // skip command chars + digits
                let mut j = i + 2;
                while j < chars.len() && chars[j].is_ascii_digit() {
                    j += 1;
                }
                s.push(' ');
                pending_ws = false;
                i = j;
                continue;
            }
        }
        if pending_ws && !s.is_empty() {
            s.push(' ');
        }
        pending_ws = false;
        s.push(c);
        i += 1;
    }
    // collapse whitespace to single spaces, trim
    let mut out = String::new();
    let mut last_ws = false;
    for c in s.chars() {
        let ws = c.is_whitespace();
        if ws {
            if !last_ws && !out.is_empty() {
                out.push(' ');
            }
            last_ws = true;
        } else {
            out.push(c);
            last_ws = false;
        }
    }
    // preg_replace("/^VVV( )?=( )?/", '', $text)
    if let Some(rest) = out.strip_prefix("VVV") {
        let rest = rest.strip_prefix(' ').unwrap_or(rest);
        let rest = rest.strip_prefix('=').unwrap_or(rest);
        out = rest.strip_prefix(' ').unwrap_or(rest).to_string();
    }
    // preg_replace("/( )?+$/", '', $text)  (trailing " +" or spaces)
    let t = out.trim_end();
    let t = t.strip_suffix('+').map(|x| x.trim_end()).unwrap_or(t);
    t.to_string()
}

/// LCWO input normalization (courselesson.php):
/// mb_strtoupper, collapse whitespace, ';' -> '?', strip commands.
pub fn normalize_input(text: &str) -> String {
    let mut s: String = text.to_uppercase();
    // collapse all whitespace to single spaces
    let mut out = String::new();
    let mut last_ws = false;
    for c in s.chars() {
        if c.is_whitespace() {
            if !last_ws && !out.is_empty() {
                out.push(' ');
            }
            last_ws = true;
        } else {
            out.push(c);
            last_ws = false;
        }
    }
    s = out.trim().to_string();
    s = s.replace(';', "?");
    stripcommands(&s)
}

/// Result of `realspeed()`: (cpm, wpm, length_seconds, characters).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RealSpeed {
    pub cpm: f64,
    pub wpm: f64,
    pub length: f64,
    pub characters: usize,
}

/// Port of PHP `realspeed($text, $wpm, $wpmeff)` (functions.php:1299).
pub fn realspeed(text: &str, wpm: f64, wpmeff: f64) -> RealSpeed {
    let text = stripcommands(text);
    let mut wpmeff = wpmeff;
    if wpmeff > wpm || wpmeff == 0.0 {
        wpmeff = wpm;
    }

    let dot_sec = 1.2 / wpm;
    let mut fdot_sec = 1.2 / wpmeff;
    // stretch all pauses by this magic formula (fitted to a measured set :)
    let stretch = 2.5 - 1.5 / (wpm / wpmeff).powf(1.25);
    fdot_sec *= stretch;
    let letterspace = 3.0 * fdot_sec;
    let wordspace = 7.0 * fdot_sec - letterspace;

    let mut length = 0.0f64;
    let mut characters = 0usize;
    for c in text.chars() {
        if c == ' ' {
            length += wordspace;
            continue;
        }
        characters += 1;
        // PHP: $char = $morsecode[mb_substr($text, $i, 1)] — exact key lookup
        let charcode = php_morsecode(c).unwrap_or("");
        let els: Vec<char> = charcode.chars().collect();
        for (j, el) in els.iter().enumerate() {
            match el {
                '.' => length += dot_sec,
                '-' => length += 3.0 * dot_sec,
                _ => {}
            }
            if j < els.len() - 1 {
                length += dot_sec; // intersymbol space
            }
        }
        length += letterspace;
    }
    if characters > 0 {
        length -= letterspace; // remove space at the end
    }

    let (cpm, wpmr) = if length > 0.0 {
        (60.0 * characters as f64 / length, 12.0 * characters as f64 / length)
    } else {
        (0.0, 0.0)
    };
    RealSpeed {
        cpm: (cpm * 10.0).round() / 10.0,
        wpm: (wpmr * 10.0).round() / 10.0,
        length: (length * 10.0).round() / 10.0,
        characters,
    }
}

/// Port of PHP `getgroups()` (functions.php:131) for the Koch course.
///
/// * `speed`/`eff` — LCWO session cw_speed/cw_eff (WpM)
/// * `lesson` — current Koch lesson (1..40)
/// * `minutes` — koch_duration (1..5)
/// * `randlength` — koch_randomlength: 0 = weighted random 2..7,
///   any other value = fixed group length
/// * `tone_random` — cw_tone_random: prepend |fXXX (500..900) per group
pub fn getgroups(
    speed: f64,
    eff: f64,
    lesson: usize,
    minutes: usize,
    randlength: usize,
    tone_random: bool,
) -> String {
    let mut eff = eff;
    if eff == 0.0 {
        eff = speed; // LCWO would generate nothing with eff=0; keep usable
    }
    let (mut len, rerandomize) = if randlength == 0 {
        (weightedrand1(), true)
    } else {
        (randlength, false)
    };

    // Actual production of the groups. We initially produce more groups than
    // needed and then cut them to get as close as possible to `minutes`.
    let mut grp: Vec<String> = Vec::new();
    let mut tmp = String::new();
    let mut c = 0;
    for _ in 1..=(minutes as f64 * 5.0 * eff * 2.0) as usize {
        tmp.push(KOCHCHAR[weightedrand2(lesson)]);
        c += 1;
        if c % len == 0 {
            if rerandomize {
                len = weightedrand1();
            }
            grp.push(tmp.clone());
            tmp.clear();
            c = 0;
            if tone_random {
                tmp = format!("|f{} ", uniform_int(500, 900));
            }
        }
    }

    let mut ret = grp.join(" ");
    let grpcnt = grp.len();
    if grpcnt == 0 {
        return ret;
    }

    // Cut to get as close as possible to minutes*60 seconds
    let rs = realspeed(&ret, speed, eff);
    if rs.length <= 0.0 {
        return ret;
    }
    let target = (minutes as f64) * 60.0;
    let n = grpcnt as f64 * target / rs.length;
    let grpcnt1 = n.floor() as usize;
    let grpcnt2 = n.ceil() as usize;

    let rs1 = realspeed(&grp[..grpcnt1.min(grpcnt)].join(" "), speed, eff);
    let rs2 = realspeed(&grp[..grpcnt2.min(grpcnt)].join(" "), speed, eff);

    ret = if (target - rs1.length).abs() < (target - rs2.length).abs() {
        grp[..grpcnt1.min(grpcnt)].join(" ")
    } else {
        grp[..grpcnt2.min(grpcnt)].join(" ")
    };
    ret
}

/// Status of a single character in the checked group (port of the colored
/// spans produced by PHP `check()`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Diff {
    /// green
    Ok,
    /// red, underlined (sent char was wrong / substituted)
    Err,
    /// blue, italic "-" (character missing in the received text)
    Miss,
}

/// Port of PHP `check($w1, $w2)` (functions.php:324): Levenshtein alignment
/// of the sent group against the received group. Returns the per-character
/// diff and the LCWO error count (substitutions + deletions + surplus
/// received characters, exactly like merge_error_spans counts them).
pub fn check(w1: &str, w2: &str) -> (Vec<(char, Diff)>, usize) {
    let l1 = w1.chars().count();
    let l2 = w2.chars().count();
    let a1: Vec<char> = w1.chars().collect();
    let a2: Vec<char> = w2.chars().collect();

    // DP matrix
    let mut a = vec![vec![0usize; l2 + 1]; l1 + 1];
    for i in 1..=l1 {
        a[i][0] = a[i - 1][0] + 1;
    }
    for j in 1..=l2 {
        a[0][j] = a[0][j - 1] + 1;
    }
    for i in 1..=l1 {
        for j in 1..=l2 {
            a[i][j] = a[i - 1][j] + 1;
            if a[i - 1][j - 1] + 1 < a[i][j] {
                a[i][j] = a[i - 1][j - 1] + 1;
            }
            if a[i][j - 1] + 1 < a[i][j] {
                a[i][j] = a[i][j - 1] + 1;
            }
            if a1[i - 1] == a2[j - 1] && a[i - 1][j - 1] < a[i][j] {
                a[i][j] = a[i - 1][j - 1];
            }
        }
    }

    // backtrace building error spans (sp1: sent-side errors, sp2: '^' marks),
    // flushing a piece at every match. Walking backwards, each flushed piece
    // is PREPENDED in PHP ($ret = green . errspan . $ret), so the final
    // result is the reverse of the piece list.
    let mut pieces: Vec<Vec<(char, Diff)>> = Vec::new();
    let mut sp1 = String::new();
    let mut sp2 = String::new();
    let mut err = 0usize;

    let flush = |sp1: &mut String, sp2: &mut String, err: &mut usize| -> Vec<(char, Diff)> {
        let (mspan, e) = merge_error_spans(sp1, sp2);
        *err += e;
        sp1.clear();
        sp2.clear();
        mspan
            .chars()
            .map(|c| if c == '^' { ('-', Diff::Miss) } else { (c, Diff::Err) })
            .collect()
    };

    let (mut i, mut j) = (l1, l2);
    while i > 0 || j > 0 {
        if i > 0 && j > 0 && a1[i - 1] == a2[j - 1] && a[i][j] == a[i - 1][j - 1] {
            let mut piece = vec![(a1[i - 1], Diff::Ok)];
            piece.extend(flush(&mut sp1, &mut sp2, &mut err));
            pieces.push(piece);
            i -= 1;
            j -= 1;
            continue;
        }
        if i > 0 && j > 0 && a[i - 1][j - 1] + 1 == a[i][j] {
            sp1.insert(0, a1[i - 1]);
            sp2.insert(0, '^');
            i -= 1;
            j -= 1;
            continue;
        }
        if j > 0 && a[i][j - 1] + 1 == a[i][j] {
            sp2.insert(0, '^');
            j -= 1;
            continue;
        }
        if i > 0 && a[i - 1][j] + 1 == a[i][j] {
            sp1.insert(0, a1[i - 1]);
            i -= 1;
            continue;
        }
        break;
    }
    let mut piece = flush(&mut sp1, &mut sp2, &mut err);
    if !piece.is_empty() {
        pieces.push(piece);
    } else {
        let _ = &mut piece;
    }

    let mut out: Vec<(char, Diff)> = Vec::new();
    for piece in pieces.iter().rev() {
        out.extend(piece.iter().cloned());
    }
    (out, err)
}

/// Port of PHP `merge_error_spans($sp1, $sp2)`: returns (mspan_chars, err)
/// where mspan = sp1 (+ extra chars of sp2 beyond len(sp1)), err = len(mspan).
fn merge_error_spans(sp1: &str, sp2: &str) -> (String, usize) {
    let l1 = sp1.chars().count();
    let l2 = sp2.chars().count();
    let mut mspan = String::new();
    if l1 > l2 {
        mspan.push_str(sp1);
    } else {
        mspan.push_str(sp1);
        let extra: String = sp2.chars().skip(l1).collect();
        mspan.push_str(&extra);
    }
    let err = mspan.chars().count();
    (mspan, err)
}

/// Standard Levenshtein distance (PHP `levenshtein()` for the course chars).
pub fn levenshtein(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let (n, m) = (a.len(), b.len());
    if n == 0 {
        return m;
    }
    if m == 0 {
        return n;
    }
    let mut prev: Vec<usize> = (0..=m).collect();
    let mut cur = vec![0usize; m + 1];
    for i in 1..=n {
        cur[0] = i;
        for j in 1..=m {
            let cost = if a[i - 1] == b[j - 1] { 0 } else { 1 };
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[m]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_kochchar() {
        assert_eq!(KOCHCHAR[0], 'K');
        assert_eq!(KOCHCHAR[1], 'M');
        assert_eq!(KOCHCHAR[2], 'U');
        assert_eq!(KOCHCHAR[40], 'X');
        assert_eq!(KOCHCHAR.len(), 41);
    }

    #[test]
    fn test_realspeed_paris() {
        // PARIS x N measures ~ the PARIS speed at eff=wpm. NOTE: realspeed()
        // calls stripcommands(), which trims the trailing space, so the last
        // word contributes 46 units + letterspace only; measured ≈ 20.3 for
        // N=10 (LCWO behavior, ported as-is).
        let text = "PARIS ".repeat(10);
        let rs = realspeed(&text, 20.0, 20.0);
        assert!((rs.wpm - 20.3).abs() < 0.15, "wpm={}", rs.wpm);
        assert!((rs.cpm - 101.5).abs() < 0.75, "cpm={}", rs.cpm);
    }

    #[test]
    fn test_realspeed_farnsworth() {
        let rs = realspeed("PARIS PARIS", 20.0, 10.0);
        // the LCWO "magic stretch" formula (2.5 - 1.5/(wpm/eff)^1.25) is an
        // approximation; measured ~11.2 wpm for a 2-word text (LCWO behavior)
        assert!(rs.wpm > 10.0 && rs.wpm < 12.0, "wpm={}", rs.wpm);
    }

    #[test]
    fn test_check_equal() {
        let (diff, err) = check("KMKM", "KMKM");
        assert_eq!(err, 0);
        assert!(diff.iter().all(|(_, d)| *d == Diff::Ok));
    }

    #[test]
    fn test_check_substitution() {
        let (diff, err) = check("KM", "KU");
        assert_eq!(err, 1);
        assert_eq!(diff[0], ('K', Diff::Ok));
        assert_eq!(diff[1], ('M', Diff::Err));
    }

    #[test]
    fn test_check_missing() {
        // user missed a character: counted as error (red)
        let (diff, err) = check("KM", "K");
        assert_eq!(err, 1);
        assert_eq!(diff[0], ('K', Diff::Ok));
        assert_eq!(diff[1], ('M', Diff::Err));
    }

    #[test]
    fn test_check_extra() {
        // user typed an extra char: PHP counts it (blue '-') via extra '^'
        let (_diff, err) = check("KM", "KMM");
        assert_eq!(err, 1);
    }

    #[test]
    fn test_levenshtein() {
        assert_eq!(levenshtein("KITTEN", "SITTING"), 3);
        assert_eq!(levenshtein("KM", "KU"), 1);
    }

    #[test]
    fn test_getgroups_shape() {
        let g = getgroups(20.0, 15.0, 5, 1, 5, false);
        let groups: Vec<&str> = g.split(' ').collect();
        assert!(!groups.is_empty());
        assert!(groups.iter().all(|gr| gr.chars().all(|c| KOCHCHAR.contains(&c))));
        // 1 minute at 20/15 -> about a minute of audio; check the timing
        let rs = realspeed(&g, 20.0, 15.0);
        assert!((rs.length - 60.0).abs() < 2.5, "len={}", rs.length);
    }

    #[test]
    fn test_getgroups_length5() {
        let g = getgroups(20.0, 15.0, 1, 1, 5, false);
        for gr in g.split(' ') {
            assert_eq!(gr.chars().count(), 5, "group {gr}");
            // lesson 1: only K and M
            assert!(gr.chars().all(|c| c == 'K' || c == 'M'), "group {gr}");
        }
    }

    #[test]
    fn test_weightedrand2_range() {
        for lesson in 1..=40usize {
            for _ in 0..200 {
                let v = weightedrand2(lesson);
                assert!(v <= lesson, "lesson={lesson} v={v}");
            }
        }
    }

    #[test]
    fn test_stripcommands() {
        // PHP preg_replace('/\s+\|[fewFEWST][0-9]+/') needs whitespace
        // BEFORE the command; a leading command is kept (exact port)
        assert_eq!(stripcommands("|f800 KM"), "|f800 KM");
        assert_eq!(stripcommands("KM |f700 MM"), "KM MM");
        let s = stripcommands("VVV = KM <AR> +");
        assert!(s.starts_with("KM"));
        assert!(s.contains('<'));
    }

    #[test]
    fn test_normalize() {
        assert_eq!(normalize_input("kmku"), "KMKU");
        assert_eq!(normalize_input("km;ku"), "KM?KU");
        assert_eq!(normalize_input("  KM   KU  "), "KM KU");
    }
}

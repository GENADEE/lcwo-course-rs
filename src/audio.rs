//! Audio playback of the jscwlib event stream via cpal.
//!
//! Signal chain is a 1:1 port of the jscwlib Web Audio graph:
//!   sine oscillator -> keying gain (hard on/off, `setValueAtTime`)
//!   -> limiter (1.8*exp(-0.115*q))
//!   -> biquad lowpass (fc follows |f events; Q = 10^(q/20), Web Audio dB)
//!   -> master volume (`playvolume`, setVolume is live in jscwlib too).

use crate::cw::{CwParams, FreqEvent, GainEvent};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::sync::{Arc, Mutex};

/// RBJ biquad low-pass coefficients (same cookbook as Web Audio).
#[derive(Clone, Copy, Debug)]
pub struct Biquad {
    pub b0: f64,
    pub b1: f64,
    pub b2: f64,
    pub a1: f64,
    pub a2: f64,
    x1: f64,
    x2: f64,
    y1: f64,
    y2: f64,
}

impl Biquad {
    pub fn lowpass(fc: f64, q_linear: f64, sample_rate: f64) -> Biquad {
        let fc = fc.min(sample_rate * 0.45).max(10.0);
        let w0 = 2.0 * std::f64::consts::PI * fc / sample_rate;
        let cw = w0.cos();
        let alpha = w0.sin() / (2.0 * q_linear);
        let a0 = 1.0 + alpha;
        Biquad {
            b0: ((1.0 - cw) / 2.0) / a0,
            b1: (1.0 - cw) / a0,
            b2: ((1.0 - cw) / 2.0) / a0,
            a1: (-2.0 * cw) / a0,
            a2: (1.0 - alpha) / a0,
            x1: 0.0,
            x2: 0.0,
            y1: 0.0,
            y2: 0.0,
        }
    }

    #[inline]
    pub fn process(&mut self, x: f64) -> f64 {
        let y = self.b0 * x + self.b1 * self.x1 + self.b2 * self.x2
            - self.a1 * self.y1
            - self.a2 * self.y2;
        self.x2 = self.x1;
        self.x1 = x;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }
}

pub fn limiter_gain(q: f64) -> f64 {
    1.8 * (-0.115 * q).exp()
}

/// Engine state shared between the UI thread and the cpal audio callback.
pub struct Engine {
    pub gains: Vec<GainEvent>,
    pub freqs: Vec<FreqEvent>,
    /// total length of the current event stream, seconds (last key event)
    pub total: f64,
    pub playing: bool,
    pub finished: bool,
    /// playback position in samples (advances only while playing)
    pub pos: u64,
    /// index into gains / freqs
    pub gi: usize,
    pub fi: usize,
    pub phase: f64,
    pub freq: f64,
    pub filterfreq: f64,
    pub biquad: Biquad,
    pub limiter: f64,
    pub volume: f64,
    pub sample_rate: f64,
}

impl Engine {
    pub fn new(sample_rate: f64) -> Engine {
        let p = CwParams::default();
        Engine {
            gains: Vec::new(),
            freqs: Vec::new(),
            total: 0.0,
            playing: false,
            finished: false,
            pos: 0,
            gi: 0,
            fi: 0,
            phase: 0.0,
            freq: p.freq,
            filterfreq: p.filterfreq,
            biquad: Biquad::lowpass(p.filterfreq, 10.0_f64.powf(p.q / 20.0), sample_rate),
            limiter: limiter_gain(p.q),
            volume: p.playvolume,
            sample_rate,
        }
    }

    pub fn set_filter_q(&mut self, fc: f64, q: f64) {
        self.filterfreq = fc;
        self.biquad = Biquad::lowpass(fc, 10.0_f64.powf(q / 20.0), self.sample_rate);
        self.limiter = limiter_gain(q);
    }
}

/// Player control shared with the audio thread.
#[derive(Clone)]
pub struct Player {
    pub engine: Arc<Mutex<Engine>>,
}

impl Player {
    pub fn new(sample_rate: f64) -> Player {
        Player {
            engine: Arc::new(Mutex::new(Engine::new(sample_rate))),
        }
    }

    /// jscwlib `play()`: generate fresh events from the current text/params
    /// and start playback from the beginning.
    pub fn play(&self, text: &str, params: &CwParams) {
        let gen = params.gen_morse_events(text);
        if gen.gains.is_empty() {
            return; // nothing to play
        }
        let total = gen.gains.last().map(|g| g.t).unwrap_or(0.0);
        let mut e = self.engine.lock().unwrap();
        e.freq = params.freq;
        e.volume = params.playvolume;
        e.gains = gen.gains;
        e.freqs = gen.freqs;
        e.total = total;
        e.gi = 0;
        e.fi = 0;
        e.pos = 0;
        e.finished = false;
        e.set_filter_q(params.filterfreq, params.q);
        e.playing = true;
    }

    /// jscwlib `pause()` when the context is suspended: resume where paused.
    pub fn resume(&self) {
        self.engine.lock().unwrap().playing = true;
    }

    pub fn pause(&self) {
        self.engine.lock().unwrap().playing = false;
    }

    /// jscwlib `playpause()`: if remaining > 0 -> pause/resume, else play.
    pub fn toggle(&self, text: &str, params: &CwParams) {
        let e = self.engine.lock().unwrap();
        let remaining = e.total - e.pos as f64 / e.sample_rate;
        let was_playing = e.playing;
        let paused_pos = e.pos;
        drop(e);
        if was_playing && remaining > 0.0 {
            self.pause();
        } else if !was_playing && paused_pos > 0 && remaining > 0.0 {
            self.resume();
        } else {
            self.play(text, params);
        }
    }

    pub fn stop(&self) {
        let mut e = self.engine.lock().unwrap();
        e.playing = false;
        e.finished = false;
        e.pos = 0;
        e.gi = 0;
        e.fi = 0;
    }

    pub fn position_seconds(&self) -> f64 {
        let e = self.engine.lock().unwrap();
        e.pos as f64 / e.sample_rate
    }

    pub fn total_seconds(&self) -> f64 {
        self.engine.lock().unwrap().total
    }

    pub fn is_playing(&self) -> bool {
        self.engine.lock().unwrap().playing
    }

    pub fn is_finished(&self) -> bool {
        self.engine.lock().unwrap().finished
    }

    pub fn set_volume(&self, v: f64) {
        self.engine.lock().unwrap().volume = v;
    }

    /// jscwlib `setFreq(x)`: oscillator frequency, live.
    pub fn set_freq_live(&self, f: f64) {
        self.engine.lock().unwrap().freq = f;
    }

    /// jscwlib `setFilter(f)` + `setQ(q)`: live.
    pub fn set_filter_live(&self, fc: f64, q: f64) {
        let mut e = self.engine.lock().unwrap();
        e.set_filter_q(fc, q);
    }

    /// Called by the audio device thread for each output block; ADDS the
    /// generated samples to `out` (silence when not playing).
    pub(crate) fn fill_into(&self, out: &mut [f32], stream_rate: f64) {
        let mut e = self.engine.lock().unwrap();
        if (stream_rate - e.sample_rate).abs() > 1.0 {
            // device rate changed: rebuild filter with the same settings
            e.sample_rate = stream_rate;
            let fc = e.filterfreq;
            let q = -((e.limiter / 1.8).ln()) / 0.115;
            e.biquad = Biquad::lowpass(fc, 10.0_f64.powf(q / 20.0), stream_rate);
        }
        if !e.playing {
            return;
        }
        let inv_sr = 1.0 / stream_rate;
        for s in out.iter_mut() {
            let t = e.pos as f64 * inv_sr;
            // advance keying events (setValueAtTime semantics: hard switch)
            while e.gi < e.gains.len() && e.gains[e.gi].t <= t {
                e.gi += 1;
            }
            // gain = value of the last event <= t
            let gain = if e.gi == 0 { 0.0 } else { e.gains[e.gi - 1].v };
            // advance freq events; jscwlib: |f changes BOTH oscillator and
            // biquad filter frequency
            while e.fi < e.freqs.len() && e.freqs[e.fi].t <= t {
                e.freq = e.freqs[e.fi].f;
                let fc = e.freqs[e.fi].f.max(50.0);
                let q = -((e.limiter / 1.8).ln()) / 0.115;
                e.biquad = Biquad::lowpass(fc, 10.0_f64.powf(q / 20.0), stream_rate);
                e.fi += 1;
            }
            e.phase += 2.0 * std::f64::consts::PI * e.freq * inv_sr;
            if e.phase > 2.0 * std::f64::consts::PI {
                e.phase -= 2.0 * std::f64::consts::PI;
            }
            let x = e.phase.sin() * gain * e.limiter;
            let y = e.biquad.process(x) * e.volume;
            *s += y as f32;
            e.pos += 1;
        }
        // auto-finish slightly after the last key event
        let t_end = e.pos as f64 * inv_sr;
        if e.total > 0.0 && t_end > e.total + 0.5 {
            e.playing = false;
            e.finished = true;
        }
    }
}

/// Build a cpal output stream mixing all `players` down to the device
/// channels (mono source).
pub fn open_stream(players: Vec<Player>) -> Result<cpal::Stream, String> {
    let host = cpal::default_host();
    let device = host
        .default_output_device()
        .ok_or_else(|| "no audio output device found".to_string())?;

    let default_cfg = device
        .default_output_config()
        .map_err(|e| format!("default_output_config failed: {e}"))?;

    let sample_format = default_cfg.sample_format();
    let cfg: cpal::StreamConfig = default_cfg.into();
    let rate = cfg.sample_rate.0 as f64;
    let channels = cfg.channels as usize;

    let err_fn = |err| eprintln!("audio stream error: {err}");

    let stream = match sample_format {
        cpal::SampleFormat::F32 => device.build_output_stream(
            &cfg,
            move |data: &mut [f32], _| write_samples(data, channels, rate, &players, |s| s),
            err_fn,
            None,
        ),
        cpal::SampleFormat::I16 => device.build_output_stream(
            &cfg,
            move |data: &mut [i16], _| {
                write_samples(data, channels, rate, &players, |s| {
                    (s * i16::MAX as f32) as i16
                })
            },
            err_fn,
            None,
        ),
        cpal::SampleFormat::U16 => device.build_output_stream(
            &cfg,
            move |data: &mut [u16], _| {
                write_samples(data, channels, rate, &players, |s| {
                    ((s * 0.5 + 0.5) * u16::MAX as f32) as u16
                })
            },
            err_fn,
            None,
        ),
        other => return Err(format!("unsupported sample format: {other:?}")),
    }
    .map_err(|e| format!("build_output_stream failed: {e}"))?;

    stream
        .play()
        .map_err(|e| format!("stream.play failed: {e}"))?;
    Ok(stream)
}

fn write_samples<T: Copy, F>(
    data: &mut [T],
    channels: usize,
    rate: f64,
    players: &[Player],
    convert: F,
) where
    F: Fn(f32) -> T,
{
    let ch = channels.max(1);
    let frames = data.len() / ch;
    let mut mono = vec![0.0f32; frames];
    for p in players {
        p.fill_into(&mut mono, rate);
    }
    for m in mono.iter_mut() {
        *m = m.clamp(-1.0, 1.0);
    }
    for (i, frame) in data.chunks_mut(ch).enumerate() {
        let val = convert(mono[i]);
        for s in frame.iter_mut() {
            *s = val;
        }
    }
}

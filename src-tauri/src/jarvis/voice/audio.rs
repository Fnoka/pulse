//! Micro et haut-parleurs. Le son du micro reste en mémoire, le temps d'être compris.
use crate::error::{AppError, AppResult};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use parking_lot::{Condvar, Mutex};
use serde::Serialize;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Durée maximale d'une question.
pub const MAX_SECONDS: usize = 30;

pub struct Sound {
    pub samples: Vec<f32>,
    pub rate: u32,
}

#[derive(Serialize, Clone, Debug)]
pub struct Mic {
    pub id: String,
    pub name: String,
}

pub fn mics() -> Vec<Mic> {
    let Ok(list) = cpal::default_host().input_devices() else { return vec![] };
    list.filter_map(|d| {
        let name = d.description().ok()?.name().to_string();
        Some(Mic { id: d.id().ok()?.to_string(), name })
    })
    .collect()
}

fn input(id: &str) -> AppResult<cpal::Device> {
    let host = cpal::default_host();
    // Micro choisi débranché : on prend celui de Windows plutôt que d'échouer.
    let chosen = (!id.is_empty()).then(|| id.parse().ok().and_then(|id| host.device_by_id(&id))).flatten();
    chosen.or_else(|| host.default_input_device()).ok_or_else(|| AppError::msg("Aucun micro trouvé. Branchez-en un, ou vérifiez les autorisations du micro dans Windows."))
}

fn rms(s: &[f32]) -> f32 {
    if s.is_empty() { 0.0 } else { (s.iter().map(|x| x * x).sum::<f32>() / s.len() as f32).sqrt() }
}

// ---------------- Micro ----------------

pub struct Recorder {
    stop: Sender<()>,
    thread: std::thread::JoinHandle<Sound>,
}

fn capture<T>(device: &cpal::Device, config: &cpal::SupportedStreamConfig, out: Arc<Mutex<Vec<f32>>>, broken: Arc<AtomicBool>) -> Result<cpal::Stream, cpal::Error>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let channels = config.channels().max(1) as usize;
    let max = config.sample_rate() as usize * MAX_SECONDS;
    device.build_input_stream(
        config.config(),
        move |data: &[T], _: &_| {
            let mut o = out.lock();
            for f in data.chunks(channels) {
                if o.len() >= max {
                    break;
                }
                o.push(f.iter().map(|s| f32::from_sample_(*s)).sum::<f32>() / channels as f32);
            }
        },
        move |e| {
            log::warn!("micro : {e}");
            if matches!(e.kind(), cpal::ErrorKind::DeviceNotAvailable | cpal::ErrorKind::StreamInvalidated) {
                broken.store(true, Ordering::Relaxed);
            }
        },
        None,
    )
}

/// Micro ouvert. À garder sur le fil qui l'a ouvert ; le fermer le libère.
pub struct Live {
    _stream: cpal::Stream,
    buf: Arc<Mutex<Vec<f32>>>,
    broken: Arc<AtomicBool>,
    pub rate: u32,
}

impl Live {
    pub fn open(mic: &str) -> AppResult<Self> {
        let device = input(mic)?;
        let fail = |e: cpal::Error| {
            let why = e.to_string();
            // Réglage de confidentialité de Windows, en anglais ou en français.
            let forbidden = ["denied", "refus", "os error 5)", "0x80070005"].iter().any(|k| why.contains(k));
            AppError::msg(if forbidden {
                "Windows interdit le micro à Pulse. Dans les Paramètres de Windows, ouvrez « Confidentialité et sécurité », « Microphone », et autorisez les applications de bureau.".into()
            } else {
                format!("Micro inaccessible : {why}")
            })
        };
        let config = device.default_input_config().map_err(fail)?;
        let (buf, broken) = (Arc::new(Mutex::new(vec![])), Arc::new(AtomicBool::new(false)));
        let (b, k) = (buf.clone(), broken.clone());
        let stream = match config.sample_format() {
            SampleFormat::F32 => capture::<f32>(&device, &config, b, k),
            SampleFormat::I16 => capture::<i16>(&device, &config, b, k),
            SampleFormat::I32 => capture::<i32>(&device, &config, b, k),
            SampleFormat::U16 => capture::<u16>(&device, &config, b, k),
            SampleFormat::U8 => capture::<u8>(&device, &config, b, k),
            f => return Err(AppError::msg(format!("Format de micro non pris en charge : {f}"))),
        }
        .map_err(fail)?;
        stream.play().map_err(fail)?;
        Ok(Live { _stream: stream, buf, broken, rate: config.sample_rate() })
    }

    /// Son reçu depuis le dernier appel ; il n'est plus gardé ici ensuite.
    pub fn take(&self) -> Vec<f32> {
        std::mem::take(&mut *self.buf.lock())
    }
    pub fn is_broken(&self) -> bool {
        self.broken.load(Ordering::Relaxed)
    }
}

/// Niveau affiché, de 0 à 1.
pub fn meter(s: &[f32]) -> f32 {
    (rms(s) * 8.0).min(1.0)
}

impl Recorder {
    /// Ouvre le micro. `level` reçoit le niveau sonore (0 à 1) une quinzaine de fois par seconde.
    pub fn start(mic: &str, level: impl Fn(f32) + Send + 'static) -> AppResult<Self> {
        let (stop, stopped) = channel();
        let (ready, started) = channel::<AppResult<()>>();
        let mic = mic.to_string();
        // Le flux audio doit rester sur le fil qui l'a créé.
        let thread = std::thread::spawn(move || {
            let live = match Live::open(&mic) {
                Ok(l) => l,
                Err(e) => {
                    let _ = ready.send(Err(e));
                    return Sound { samples: vec![], rate: 16_000 };
                }
            };
            let _ = ready.send(Ok(()));
            let mut seen = 0;
            while matches!(stopped.recv_timeout(Duration::from_millis(66)), Err(std::sync::mpsc::RecvTimeoutError::Timeout)) {
                let b = live.buf.lock();
                let l = meter(&b[seen.min(b.len())..]);
                seen = b.len();
                drop(b);
                level(l);
            }
            Sound { samples: live.take(), rate: live.rate }
        });
        started.recv().unwrap_or_else(|_| Err(AppError::msg("Micro inaccessible")))?;
        Ok(Recorder { stop, thread })
    }

    pub fn finish(self) -> Sound {
        let _ = self.stop.send(());
        self.thread.join().unwrap_or(Sound { samples: vec![], rate: 16_000 })
    }
}

impl Sound {
    pub fn seconds(&self) -> f32 {
        self.samples.len() as f32 / self.rate.max(1) as f32
    }
    /// Silence ou bruit de fond : inutile de chercher des mots.
    pub fn is_silent(&self) -> bool {
        let window = (self.rate as usize / 10).max(1);
        self.samples.chunks(window).map(rms).fold(0.0, f32::max) < 0.006
    }
}

// ---------------- Haut-parleurs ----------------

/// Conversion de fréquence par interpolation : suffisant pour de la voix.
/// Elle continue d'un morceau à l'autre, sans craquement à la jonction.
struct Stretch {
    step: f64,
    at: f64,
    last: Option<f32>,
}

impl Stretch {
    fn new(from: u32, to: u32) -> Self {
        Stretch { step: from as f64 / to as f64, at: 0.0, last: None }
    }
    fn feed(&mut self, s: &[f32]) -> Vec<f32> {
        if self.step == 1.0 {
            return s.to_vec();
        }
        // La dernière valeur du morceau précédent sert de point de départ.
        let s: Vec<f32> = self.last.into_iter().chain(s.iter().copied()).collect();
        let Some(end) = s.last().copied() else { return vec![] };
        let mut out = Vec::with_capacity((s.len() as f64 / self.step) as usize + 1);
        while self.at + 1.0 < s.len() as f64 {
            let (a, f) = (self.at as usize, self.at.fract() as f32);
            out.push(s[a] * (1.0 - f) + s[a + 1] * f);
            self.at += self.step;
        }
        self.at -= (s.len() - 1) as f64;
        self.last = Some(end);
        out
    }
}

/// Deux notes discrètes : elles montent quand un appel commence, et descendent quand il finit.
pub fn chime(up: bool) -> Sound {
    const RATE: u32 = 24_000;
    let notes = if up { [587.33f32, 880.0] } else { [880.0, 587.33] };
    let len = RATE as usize * 13 / 100;
    let samples = notes
        .iter()
        .flat_map(|f| {
            (0..len).map(move |i| {
                let t = i as f32 / RATE as f32;
                // Attaque douce, puis la note s'éteint.
                let shape = (t / 0.008).min(1.0) * (-t * 22.0).exp();
                ((t * f * std::f32::consts::TAU).sin() + 0.25 * (t * f * 2.0 * std::f32::consts::TAU).sin()) * shape * 0.35
            })
        })
        .collect();
    Sound { samples, rate: RATE }
}

#[derive(Default)]
struct Queue {
    samples: VecDeque<f32>,
    /// Plus rien à venir : la lecture se termine quand la file est vide.
    closed: bool,
}

/// Lecture phrase par phrase, interruptible à tout moment.
#[derive(Clone)]
pub struct Player {
    queue: Arc<(Mutex<Queue>, Condvar)>,
    stopped: Arc<AtomicBool>,
    rate: u32,
}

fn play<T>(device: &cpal::Device, config: &cpal::SupportedStreamConfig, queue: Arc<(Mutex<Queue>, Condvar)>) -> Result<cpal::Stream, cpal::Error>
where
    T: SizedSample + FromSample<f32>,
{
    let channels = config.channels().max(1) as usize;
    device.build_output_stream(
        config.config(),
        move |data: &mut [T], _: &_| {
            let mut q = queue.0.lock();
            for frame in data.chunks_mut(channels) {
                let v = T::from_sample_(q.samples.pop_front().unwrap_or(0.0));
                frame.fill(v);
            }
            if q.samples.is_empty() {
                queue.1.notify_all();
            }
        },
        |e| log::warn!("haut-parleurs : {e}"),
        None,
    )
}

impl Player {
    pub fn new() -> AppResult<Self> {
        let queue = Arc::new((Mutex::new(Queue::default()), Condvar::new()));
        let stopped = Arc::new(AtomicBool::new(false));
        let (ready, started) = channel::<AppResult<u32>>();
        let (q, s) = (queue.clone(), stopped.clone());
        std::thread::spawn(move || {
            let open = || -> AppResult<(cpal::Stream, u32)> {
                let device = cpal::default_host().default_output_device().ok_or_else(|| AppError::msg("Aucune sortie audio trouvée."))?;
                let fail = |e: cpal::Error| AppError::msg(format!("Sortie audio inaccessible : {e}"));
                let config = device.default_output_config().map_err(fail)?;
                let stream = match config.sample_format() {
                    SampleFormat::F32 => play::<f32>(&device, &config, q.clone()),
                    SampleFormat::I16 => play::<i16>(&device, &config, q.clone()),
                    SampleFormat::I32 => play::<i32>(&device, &config, q.clone()),
                    f => return Err(AppError::msg(format!("Format de sortie non pris en charge : {f}"))),
                }
                .map_err(fail)?;
                stream.play().map_err(fail)?;
                Ok((stream, config.sample_rate()))
            };
            let stream = match open() {
                Ok((st, rate)) => {
                    let _ = ready.send(Ok(rate));
                    st
                }
                Err(e) => {
                    let _ = ready.send(Err(e));
                    return;
                }
            };
            let mut g = q.0.lock();
            while !(s.load(Ordering::Relaxed) || g.closed && g.samples.is_empty()) {
                q.1.wait_for(&mut g, Duration::from_millis(100));
            }
            drop(g);
            // Laisse sortir le dernier morceau déjà confié à la carte son.
            if !s.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(180));
            }
            drop(stream);
            s.store(true, Ordering::Relaxed);
            q.1.notify_all();
        });
        let rate = started.recv().unwrap_or_else(|_| Err(AppError::msg("Sortie audio inaccessible")))?;
        Ok(Player { queue, stopped, rate })
    }

    pub fn push(&self, sound: &Sound, volume: f32) {
        self.pour(sound.rate, volume)(&sound.samples);
    }
    /// Pour un son qui arrive par morceaux.
    pub fn pour(&self, rate: u32, volume: f32) -> impl FnMut(&[f32]) {
        let (queue, mut stretch) = (self.queue.clone(), Stretch::new(rate, self.rate));
        move |s| {
            let s = stretch.feed(s);
            queue.0.lock().samples.extend(s.into_iter().map(|x| (x * volume).clamp(-1.0, 1.0)));
        }
    }
    /// Silence immédiat.
    pub fn stop(&self) {
        self.stopped.store(true, Ordering::Relaxed);
        self.queue.0.lock().samples.clear();
        self.queue.1.notify_all();
    }
    pub fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::Relaxed)
    }
    /// Attend la fin de la lecture.
    pub fn finish(&self) {
        let mut g = self.queue.0.lock();
        g.closed = true;
        let limit = Instant::now() + Duration::from_secs(300);
        while !self.is_stopped() && Instant::now() < limit {
            self.queue.1.wait_for(&mut g, Duration::from_millis(100));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resamples_and_detects_silence() {
        let s: Vec<f32> = (0..2400).map(|i| (i as f32 * 0.05).sin() * 0.3).collect();
        let resample = |s: &[f32], from, to| Stretch::new(from, to).feed(s);
        let up = resample(&s, 24_000, 48_000);
        assert_eq!(up.len(), 4798);
        assert!((up[200] - s[100]).abs() < 1e-6 && (up[201] - (s[100] + s[101]) / 2.0).abs() < 1e-6);
        assert_eq!(resample(&s, 44_100, 44_100), s);
        // En morceaux de taille quelconque, le résultat est le même qu'en une fois.
        for to in [48_000, 44_100, 16_000] {
            let mut st = Stretch::new(24_000, to);
            let cut: Vec<f32> = s.chunks(37).flat_map(|c| st.feed(c)).collect();
            let whole = resample(&s, 24_000, to);
            assert!(cut.len().abs_diff(whole.len()) <= 1 && cut.iter().zip(&whole).all(|(a, b)| (a - b).abs() < 1e-3), "{to}");
        }
        let c = chime(true);
        assert!(c.seconds() < 0.3 && c.samples.iter().all(|x| x.abs() < 0.5) && !c.is_silent());
        assert!(!Sound { samples: s, rate: 24_000 }.is_silent());
        assert!(Sound { samples: vec![0.001; 24_000], rate: 24_000 }.is_silent());
        assert!(Sound { samples: vec![], rate: 24_000 }.is_silent());
    }
}

#[cfg(test)]
mod device {
    use super::*;

    /// Lecture réelle sur une sortie audio : PULSE_TEST_AUDIO=1.
    #[test]
    fn plays_in_real_time() {
        if std::env::var("PULSE_TEST_AUDIO").is_err() {
            return;
        }
        let tone = |s: usize| Sound { samples: (0..44_100 * s).map(|i| (i as f32 * 440.0 * 6.2832 / 44_100.0).sin() * 0.3).collect(), rate: 44_100 };
        let p = Player::new().unwrap();
        let t = Instant::now();
        p.push(&tone(1), 1.0);
        p.push(&tone(1), 1.0);
        p.finish();
        let d = t.elapsed().as_secs_f32();
        println!("2 s de son jouées en {d:.2} s à {} Hz", p.rate);
        // Certaines sorties (PulseAudio) gardent une à deux secondes d'avance.
        assert!((1.8..6.0).contains(&d), "{d}");
        // Coupure immédiate.
        let p = Player::new().unwrap();
        p.push(&tone(5), 1.0);
        let q = p.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            q.stop();
        });
        let t = Instant::now();
        p.finish();
        assert!(t.elapsed() < Duration::from_millis(700));
        // Une vraie phrase, si les modèles sont là.
        if let Ok(root) = std::env::var("PULSE_TEST_VOICE") {
            let mouth = super::super::engine::Mouth::load(std::path::Path::new(&root)).unwrap();
            let p = Player::new().unwrap();
            for s in ["Vous avez dépensé soixante quatorze euros cinquante en restaurants.", "Le compte est bon."] {
                p.push(&mouth.say(s, 6, 1.0).unwrap(), 0.9);
            }
            p.finish();
        }
    }
}

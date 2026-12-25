//! Reproductor del editor del Clipper: ffmpeg decodifica el video y el sonido, y el sonido marca el
//! ritmo. Corre en su propio hilo; la ventana le pide cosas y lee el último cuadro.

use crate::sync::LockExt;
use crate::clip_edit::skip_cut;
use crate::clip_sources::{probe, tool};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SizedSample};
use std::collections::VecDeque;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Ancho del video en el editor: alcanza para verlo y no carga la compu.
const WIDTH: i64 = 640;
const FPS: f64 = 30.0;
const VOLUME: f32 = 0.8;
/// Si el sonido no arranca en este tiempo, el ritmo lo marca el reloj.
const AUDIO_PATIENCE: f64 = 1.5;
/// Un cuadro con este atraso ya no se muestra.
const LATE: f64 = 0.12;
/// Segundos de sonido decodificados por adelantado.
const AUDIO_AHEAD: f64 = 1.0;

/// Hay algo nuevo para dibujar en la ventana.
static DIRTY: AtomicBool = AtomicBool::new(false);

pub fn take_dirty() -> bool {
    DIRTY.swap(false, Ordering::Relaxed)
}

fn mark_dirty() {
    DIRTY.store(true, Ordering::Relaxed);
}

/// Un cuadro listo para dibujar, en RGBA opaco.
#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Debug)]
enum Command {
    Open(PathBuf, f64),
    Seek(f64),
    Play { from: f64, stop: Option<f64>, cuts: Vec<(f64, f64)> },
    Pause,
    Close,
}

#[derive(Default)]
struct Shared {
    frame: Mutex<Option<Frame>>,
    position: AtomicU64,
    playing: AtomicBool,
}

impl Shared {
    fn publish(&self, frame: Frame) {
        *self.frame.locked() = Some(frame);
        mark_dirty();
    }

    fn set_position(&self, at: f64) {
        self.position.store(at.to_bits(), Ordering::Relaxed);
        mark_dirty();
    }

    fn set_playing(&self, playing: bool) {
        self.playing.store(playing, Ordering::Relaxed);
        mark_dirty();
    }
}

/// El reproductor. Se usa desde la ventana: nada de esto bloquea.
pub struct Player {
    orders: Sender<Command>,
    shared: Arc<Shared>,
}

impl Player {
    pub fn new() -> Self {
        Self::build(true)
    }

    fn build(sound: bool) -> Self {
        let (orders, inbox) = channel();
        let shared = Arc::new(Shared::default());
        let state = shared.clone();
        std::thread::spawn(move || {
            let mut worker = Worker { shared: state, sound, source: None, session: None, stop: None, cuts: Vec::new() };
            loop {
                let first = if worker.session.is_some() {
                    match inbox.recv_timeout(Duration::from_millis(15)) {
                        Ok(command) => Some(command),
                        Err(RecvTimeoutError::Timeout) => None,
                        Err(RecvTimeoutError::Disconnected) => break,
                    }
                } else {
                    match inbox.recv() {
                        Ok(command) => Some(command),
                        Err(_) => break,
                    }
                };
                let commands: Vec<Command> = first.into_iter().chain(inbox.try_iter()).collect();
                // Al arrastrar llegan muchos saltos juntos: solo vale el último
                let last_seek = commands.iter().rposition(|c| matches!(c, Command::Seek(_)));
                for (index, command) in commands.into_iter().enumerate() {
                    if !matches!(command, Command::Seek(_)) || Some(index) == last_seek {
                        worker.handle(command);
                    }
                }
                worker.tick();
            }
        });
        Player { orders, shared }
    }

    pub fn open(&self, path: &Path, at: f64) {
        let _ = self.orders.send(Command::Open(path.to_path_buf(), at));
    }

    pub fn seek(&self, at: f64) {
        self.shared.set_position(at);
        let _ = self.orders.send(Command::Seek(at));
    }

    /// Reproduce desde `from`, saltando `cuts`; con `stop`, se pausa al llegar ahí.
    pub fn play(&self, from: f64, stop: Option<f64>, cuts: Vec<(f64, f64)>) {
        self.shared.set_position(from);
        self.shared.playing.store(true, Ordering::Relaxed);
        let _ = self.orders.send(Command::Play { from, stop, cuts });
    }

    pub fn pause(&self) {
        self.shared.playing.store(false, Ordering::Relaxed);
        let _ = self.orders.send(Command::Pause);
    }

    pub fn close(&self) {
        self.shared.playing.store(false, Ordering::Relaxed);
        let _ = self.orders.send(Command::Close);
    }

    pub fn position(&self) -> f64 {
        f64::from_bits(self.shared.position.load(Ordering::Relaxed))
    }

    pub fn playing(&self) -> bool {
        self.shared.playing.load(Ordering::Relaxed)
    }

    /// El último cuadro, si llegó uno desde la vez anterior.
    pub fn take_frame(&self) -> Option<Frame> {
        self.shared.frame.locked().take()
    }
}

impl Default for Player {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone)]
struct Source {
    path: PathBuf,
    width: u32,
    height: u32,
    audio: bool,
}

impl Source {
    fn scale(&self) -> String {
        format!("scale={}:{}", self.width, self.height)
    }

    fn frame_size(&self) -> usize {
        self.width as usize * self.height as usize * 4
    }
}

/// El alto del video en el editor: par, con la misma forma que el original.
fn scaled_height(width: i64, height: i64) -> u32 {
    let scaled = (WIDTH as f64 * height as f64 / width.max(1) as f64).round() as u32;
    (scaled - scaled % 2).max(2)
}

struct Worker {
    shared: Arc<Shared>,
    sound: bool,
    source: Option<Source>,
    session: Option<Session>,
    stop: Option<f64>,
    cuts: Vec<(f64, f64)>,
}

impl Worker {
    fn handle(&mut self, command: Command) {
        match command {
            Command::Open(path, at) => {
                self.session = None;
                self.shared.set_playing(false);
                let info = probe(&path);
                self.source = (info.width > 0 && info.height > 0).then(|| Source { path, width: WIDTH as u32, height: scaled_height(info.width, info.height), audio: info.audio });
                self.shared.set_position(at);
                self.show(at);
            }
            Command::Seek(at) => {
                // Saltar más allá de la selección la deja atrás: si no, vuelve y se frena
                if self.stop.is_some_and(|stop| at >= stop) {
                    self.stop = None;
                }
                if self.session.is_some() {
                    self.start(at);
                } else {
                    self.show(at);
                }
            }
            Command::Play { from, stop, cuts } => {
                (self.stop, self.cuts) = (stop, cuts);
                self.start(from);
            }
            Command::Pause => {
                self.session = None;
                self.shared.set_playing(false);
            }
            Command::Close => {
                self.session = None;
                self.source = None;
                self.shared.set_playing(false);
                *self.shared.frame.locked() = None;
            }
        }
    }

    fn start(&mut self, from: f64) {
        // El anterior se cierra antes: dos a la vez se pisarían el sonido
        self.session = None;
        let Some(source) = self.source.clone() else {
            self.shared.set_playing(false);
            return;
        };
        self.shared.set_position(from);
        self.shared.set_playing(true);
        self.session = Some(Session::start(&source, from, self.sound, self.shared.clone()));
    }

    /// Un cuadro suelto, con el video en pausa.
    fn show(&self, at: f64) {
        let Some(source) = &self.source else { return };
        let output = tool("ffmpeg").args(["-v", "error", "-ss", &format!("{:.3}", at.max(0.0)), "-i"]).arg(&source.path).args(["-frames:v", "1", "-vf", &source.scale(), "-f", "rawvideo", "-pix_fmt", "rgba", "-"]).output();
        if let Ok(output) = output {
            if output.stdout.len() == source.frame_size() {
                self.shared.publish(Frame { width: source.width, height: source.height, rgba: output.stdout });
            }
        }
    }

    fn tick(&mut self) {
        let Some(session) = &self.session else { return };
        let now = session.clock.now();
        self.shared.set_position(now);
        if let Some(next) = skip_cut(now, &self.cuts) {
            self.start(next);
        } else if self.stop.is_some_and(|stop| now >= stop) {
            let stop = self.stop.take().unwrap_or(now);
            self.session = None;
            self.shared.set_position(stop);
            self.shared.set_playing(false);
        } else if session.ended.load(Ordering::Relaxed) {
            self.session = None;
            self.shared.set_playing(false);
        }
    }
}

/// El sonido decodificado, esperando que lo pida la placa.
#[derive(Default)]
struct Sound {
    queue: Mutex<VecDeque<f32>>,
    played: AtomicU64,
    finished: AtomicBool,
}

/// La hora del video: la marca el sonido mientras suena y, si no hay, el reloj.
fn clock_time(from: f64, played: f64, wall: f64, sounding: bool) -> f64 {
    if sounding {
        from + played
    } else {
        from + wall.max(played)
    }
}

struct Clock {
    from: f64,
    started: Instant,
    sound: Option<(Arc<Sound>, f64)>,
}

impl Clock {
    fn now(&self) -> f64 {
        let wall = self.started.elapsed().as_secs_f64();
        let Some((sound, rate)) = &self.sound else { return self.from + wall };
        let played = sound.played.load(Ordering::Relaxed) as f64 / rate;
        let drained = sound.finished.load(Ordering::Relaxed) && sound.queue.locked().is_empty();
        let waiting = played == 0.0 && wall > AUDIO_PATIENCE;
        clock_time(self.from, played, wall, !drained && !waiting)
    }
}

fn output_stream<T: SizedSample + FromSample<f32>>(device: &cpal::Device, config: &cpal::StreamConfig, sound: Arc<Sound>) -> Option<cpal::Stream> {
    device
        .build_output_stream(
            config,
            move |out: &mut [T], _| {
                let mut queue = sound.queue.locked();
                let mut played = 0;
                for slot in out.iter_mut() {
                    *slot = T::from_sample(queue.pop_front().map_or(0.0, |sample| {
                        played += 1;
                        sample * VOLUME
                    }));
                }
                sound.played.fetch_add(played, Ordering::Relaxed);
            },
            |e| tracing::warn!("Sonido del editor: {e}"),
            None,
        )
        .ok()
}

/// Abre la salida de sonido de Windows. Devuelve también (muestras por segundo, canales).
fn open_output(sound: &Arc<Sound>) -> Option<(cpal::Stream, u32, u16)> {
    let device = cpal::default_host().default_output_device()?;
    let supported = device.default_output_config().ok()?;
    let config = supported.config();
    let stream = match supported.sample_format() {
        cpal::SampleFormat::F32 => output_stream::<f32>(&device, &config, sound.clone()),
        cpal::SampleFormat::I16 => output_stream::<i16>(&device, &config, sound.clone()),
        cpal::SampleFormat::U16 => output_stream::<u16>(&device, &config, sound.clone()),
        cpal::SampleFormat::I32 => output_stream::<i32>(&device, &config, sound.clone()),
        _ => None,
    }?;
    stream.play().ok()?;
    Some((stream, config.sample_rate.0, config.channels))
}

/// Una pasada de reproducción: al soltarla se corta todo.
struct Session {
    clock: Arc<Clock>,
    ended: Arc<AtomicBool>,
    cancel: Arc<AtomicBool>,
    children: Arc<Mutex<Vec<Child>>>,
    threads: Vec<JoinHandle<()>>,
    _output: Option<cpal::Stream>,
}

impl Session {
    fn start(source: &Source, from: f64, sound: bool, shared: Arc<Shared>) -> Self {
        let cancel = Arc::new(AtomicBool::new(false));
        let ended = Arc::new(AtomicBool::new(false));
        let children = Arc::new(Mutex::new(Vec::new()));
        let mut threads = Vec::new();
        let queue = Arc::new(Sound::default());
        let output = if sound && source.audio { open_output(&queue) } else { None };
        let rate = output.as_ref().map(|(_, rate, channels)| (*rate, *channels));
        if let Some((rate, channels)) = rate {
            let (path, cancel, children, queue) = (source.path.clone(), cancel.clone(), children.clone(), queue.clone());
            threads.push(std::thread::spawn(move || read_sound(&path, from, rate, channels, &queue, &cancel, &children)));
        }
        let clock = Arc::new(Clock { from, started: Instant::now(), sound: rate.map(|(rate, channels)| (queue, f64::from(rate) * f64::from(channels))) });
        let (video, timer, stop, done, running) = (source.clone(), clock.clone(), cancel.clone(), ended.clone(), children.clone());
        threads.push(std::thread::spawn(move || {
            read_video(&video, from, &timer, &stop, &running, &shared);
            done.store(true, Ordering::Relaxed);
        }));
        Session { clock, ended, cancel, children, threads, _output: output.map(|(stream, _, _)| stream) }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        for child in self.children.locked().iter_mut() {
            let _ = child.kill();
            let _ = child.wait();
        }
        self.threads.drain(..).for_each(|thread| {
            let _ = thread.join();
        });
    }
}

fn read_sound(path: &Path, from: f64, rate: u32, channels: u16, sound: &Sound, cancel: &AtomicBool, children: &Mutex<Vec<Child>>) {
    let child = tool("ffmpeg")
        .args(["-v", "error", "-ss", &format!("{:.3}", from.max(0.0)), "-i"])
        .arg(path)
        .args(["-vn", "-map", "0:a:0", "-ac", &channels.to_string(), "-ar", &rate.to_string(), "-f", "f32le", "-"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();
    let Ok(mut child) = child else {
        sound.finished.store(true, Ordering::Relaxed);
        return;
    };
    let stdout = child.stdout.take();
    children.locked().push(child);
    let limit = (f64::from(rate) * f64::from(channels) * AUDIO_AHEAD) as usize;
    let mut buffer = [0u8; 16384];
    let mut rest: Vec<u8> = Vec::new();
    if let Some(mut stdout) = stdout {
        while !cancel.load(Ordering::Relaxed) {
            let Ok(count) = stdout.read(&mut buffer) else { break };
            if count == 0 {
                break;
            }
            rest.extend_from_slice(&buffer[..count]);
            let whole = rest.len() - rest.len() % 4;
            let samples: Vec<f32> = rest[..whole].as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect();
            rest.drain(..whole);
            sound.queue.locked().extend(samples);
            while sound.queue.locked().len() > limit && !cancel.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }
    sound.finished.store(true, Ordering::Relaxed);
}

fn read_video(source: &Source, from: f64, clock: &Clock, cancel: &AtomicBool, children: &Mutex<Vec<Child>>, shared: &Shared) {
    let child = tool("ffmpeg")
        .args(["-v", "error", "-ss", &format!("{:.3}", from.max(0.0)), "-i"])
        .arg(&source.path)
        .args(["-an", "-map", "0:v:0", "-vf", &format!("fps={FPS},{}", source.scale()), "-f", "rawvideo", "-pix_fmt", "rgba", "-"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();
    let Ok(mut child) = child else { return };
    let stdout = child.stdout.take();
    children.locked().push(child);
    let Some(mut stdout) = stdout else { return };
    for index in 0u64.. {
        let mut rgba = vec![0u8; source.frame_size()];
        if cancel.load(Ordering::Relaxed) || stdout.read_exact(&mut rgba).is_err() {
            return;
        }
        let due = from + index as f64 / FPS;
        loop {
            if cancel.load(Ordering::Relaxed) {
                return;
            }
            let wait = due - clock.now();
            if wait <= 0.005 {
                break;
            }
            std::thread::sleep(Duration::from_secs_f64(wait.min(0.01)));
        }
        if clock.now() - due <= LATE {
            shared.publish(Frame { width: source.width, height: source.height, rgba });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clip_sources::ffmpeg_for_tests;

    fn wait_for(limit: f64, mut done: impl FnMut() -> bool) -> bool {
        let start = Instant::now();
        while start.elapsed().as_secs_f64() < limit {
            if done() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    }

    fn sample_video(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("hub_player_{}_{name}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("video.mp4");
        let made = tool("ffmpeg")
            .args(["-y", "-v", "error", "-f", "lavfi", "-i", "testsrc=size=1280x720:rate=30:duration=6", "-f", "lavfi", "-i", "sine=frequency=440:duration=6", "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-c:a", "aac", "-shortest"])
            .arg(&path)
            .output()
            .unwrap();
        assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
        path
    }

    #[test]
    fn el_alto_es_par_y_conserva_la_forma() {
        assert_eq!(scaled_height(1920, 1080), 360);
        assert_eq!(scaled_height(1080, 1920), 1138);
        assert_eq!(scaled_height(0, 0), 2);
    }

    #[test]
    fn el_sonido_marca_el_ritmo_y_si_falta_lo_marca_el_reloj() {
        assert_eq!(clock_time(10.0, 2.0, 2.3, true), 12.0);
        assert_eq!(clock_time(10.0, 2.0, 2.3, false), 12.3);
        assert_eq!(clock_time(10.0, 3.0, 2.0, false), 13.0);
    }

    #[test]
    fn muestra_cuadros_salta_tramos_y_frena_donde_se_pidio() {
        if !ffmpeg_for_tests() {
            return;
        }
        let path = sample_video("todo");
        let player = Player::build(false);

        player.open(&path, 1.0);
        assert!(wait_for(10.0, || player.shared.frame.lock().unwrap().is_some()), "no llegó el primer cuadro");
        let frame = player.take_frame().unwrap();
        assert_eq!((frame.width, frame.height, frame.rgba.len()), (640, 360, 640 * 360 * 4));
        assert!(frame.rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 255));

        player.seek(3.0);
        assert!(wait_for(10.0, || player.take_frame().is_some()), "no llegó el cuadro del salto");
        assert_eq!(player.position(), 3.0);

        // Del segundo 0,5 al 1 se salta del 1 al 3: el tramo quitado nunca se ve
        let start = Instant::now();
        player.play(0.5, Some(3.6), vec![(1.0, 3.0)]);
        let (mut frames, mut inside) = (0, 0);
        while player.playing() && start.elapsed().as_secs_f64() < 15.0 {
            if player.take_frame().is_some() {
                frames += 1;
            }
            let at = player.position();
            if (1.15..2.85).contains(&at) {
                inside += 1;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!player.playing(), "no frenó");
        assert_eq!(player.position(), 3.6);
        assert!(frames >= 15, "mostró {frames} cuadros");
        assert_eq!(inside, 0, "pasó por el tramo quitado");
        // Tardó lo que dura lo que queda (1,1 s), no los 3,1 s enteros
        assert!(start.elapsed().as_secs_f64() < 2.8, "tardó {:?}", start.elapsed());

        player.play(5.7, None, Vec::new());
        assert!(wait_for(6.0, || !player.playing()), "no terminó al llegar al final");

        player.play(0.0, None, Vec::new());
        assert!(wait_for(5.0, || player.position() > 0.2));
        player.pause();
        assert!(wait_for(3.0, || !player.playing()));
        player.close();
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn un_archivo_roto_no_rompe_nada() {
        let player = Player::build(false);
        player.open(Path::new("no_existe.mp4"), 0.0);
        player.seek(1.0);
        player.play(0.0, None, Vec::new());
        assert!(wait_for(5.0, || !player.playing()));
        assert!(player.take_frame().is_none());
    }
}

//! Genera un .wav con una voz neuronal y mide cuánto tarda, sin reproducirlo.
//!
//!     cargo run -p hub --example piper_wav -- <modelo .onnx> <salida .wav> "texto" ["otro texto"]

use hub::tts_piper::{engine_dir, spawn, PiperJob};
use std::path::PathBuf;
use std::time::Instant;
use tokio::sync::oneshot;

fn main() {
    let mut args = std::env::args().skip(1);
    let model = PathBuf::from(args.next().expect("falta el modelo"));
    let dest = PathBuf::from(args.next().expect("falta la salida"));
    let piper = spawn(engine_dir().expect("faltan los archivos de motor-voz"));
    for text in args {
        let (reply, answer) = oneshot::channel();
        let started = Instant::now();
        piper
            .send(PiperJob { model: model.clone(), text: text.clone(), length_scale: 1.0, dest: dest.clone(), reply })
            .expect("motor");
        answer.blocking_recv().expect("respuesta").expect("audio");
        println!("{:.2} s  {text}", started.elapsed().as_secs_f32());
    }
}

//! Muestra los fonemas que arma espeak-ng, para compararlos con los de Piper en Python.
//!
//!     cargo run -p hub --example piper_phonemes -- <carpeta con espeak-ng-data> <voz> "texto" ["otro texto"]

fn main() {
    let mut args = std::env::args().skip(1);
    std::env::set_var("PIPER_ESPEAKNG_DATA_DIRECTORY", args.next().expect("falta la carpeta"));
    let voice = args.next().expect("falta la voz");
    for text in args {
        println!("{}", serde_json::to_string(&hub::tts_piper::phonemize(&text, &voice).expect("fonemas")).unwrap());
    }
}

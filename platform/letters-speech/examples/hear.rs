use std::{path::Path, sync::Arc, time::Instant};
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let model = Arc::new(letters_speech::Model::open(Path::new(&a[1]), 2).unwrap());
    let raw = std::fs::read(&a[2]).unwrap();
    let sound: Vec<f32> = raw.chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect();
    let mut l = letters_speech::Listener::new(model, "en");
    let t = Instant::now();
    let mut said = String::new();
    for part in sound.chunks(1234) { said += &l.hear(part).unwrap(); }
    println!("{said}\n{:?}", t.elapsed());
}

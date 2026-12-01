//! Decodes `.spx` files to `.wav` beside them, for checking real
//! dictionaries' sounds by ear: `cargo run --example spx2wav -- <file>...`.

fn main() {
    for path in std::env::args().skip(1) {
        let bytes = std::fs::read(&path).expect("read input");
        match speex::decode(&bytes) {
            Some(wav) => {
                let out = format!("{path}.wav");
                std::fs::write(&out, wav.to_bytes()).expect("write output");
                let seconds = wav.samples.len() as f64
                    / f64::from(wav.sample_rate)
                    / f64::from(wav.channels);
                println!(
                    "{path}: {} Hz, {} channel(s), {seconds:.2} s -> {out}",
                    wav.sample_rate, wav.channels
                );
            }
            None => println!("{path}: not decodable"),
        }
    }
}

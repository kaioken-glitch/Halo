//! Decode probe: fetch /api/stream/<id> from lb-server, decode it fully, then test seeking.
//! Usage: cargo run --release -p lb-audio --example probe -- <youtubeId> [serverUrl]

use std::io::{Cursor, ErrorKind, Read};
use std::time::Instant;

use symphonia::core::codecs::DecoderOptions;
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::{FormatOptions, SeekMode, SeekTo};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use symphonia::core::units::Time;

fn main() {
    let mut args = std::env::args().skip(1);
    let Some(id) = args.next() else {
        eprintln!("usage: probe <youtubeId> [serverUrl]");
        return;
    };
    let server = args
        .next()
        .unwrap_or_else(|| "http://127.0.0.1:3001".to_string());
    if let Err(e) = run(&server, &id) {
        eprintln!("FAIL: {e}");
        std::process::exit(1);
    }
}

fn run(server: &str, id: &str) -> Result<(), Box<dyn std::error::Error>> {
    let url = format!("{server}/api/stream/{id}");
    let t0 = Instant::now();
    let resp = ureq::get(&url).call()?;
    let ctype = resp.content_type().to_string();
    let mut bytes = Vec::new();
    resp.into_reader().read_to_end(&mut bytes)?;
    println!(
        "downloaded {} bytes in {} ms, content-type {ctype}",
        bytes.len(),
        t0.elapsed().as_millis()
    );

    let mss = MediaSourceStream::new(Box::new(Cursor::new(bytes)), Default::default());
    let mut hint = Hint::new();
    hint.mime_type(&ctype);
    hint.with_extension("m4a");

    let mut format = symphonia::default::get_probe()
        .format(
            &hint,
            mss,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )?
        .format;
    let track = format.default_track().ok_or("no audio track")?.clone();
    let track_id = track.id;
    let params = track.codec_params;
    println!(
        "codec {:?}, {:?} Hz, channels {:?}",
        params.codec, params.sample_rate, params.channels
    );

    let mut decoder = symphonia::default::get_codecs().make(&params, &DecoderOptions::default())?;
    let (mut packets, mut frames) = (0u64, 0u64);
    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(SymphoniaError::IoError(e)) if e.kind() == ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(e.into()),
        };
        if packet.track_id() != track_id {
            continue;
        }
        match decoder.decode(&packet) {
            Ok(buf) => {
                packets += 1;
                frames += buf.frames() as u64;
            }
            Err(SymphoniaError::DecodeError(e)) => eprintln!("decode error (skipped): {e}"),
            Err(e) => return Err(e.into()),
        }
    }
    let rate = f64::from(params.sample_rate.unwrap_or(44_100));
    println!(
        "decoded {packets} packets = {:.1} s of audio",
        frames as f64 / rate
    );

    match format.seek(
        SeekMode::Accurate,
        SeekTo::Time {
            time: Time::new(30, 0.0),
            track_id: Some(track_id),
        },
    ) {
        Ok(s) => println!("seek to 30 s OK (landed at ts {})", s.actual_ts),
        Err(e) => println!("SEEK FAILED: {e}"),
    }
    Ok(())
}
